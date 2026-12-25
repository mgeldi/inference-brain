//! An install downloads without the lock the lifecycle requests take, and publishes over what the
//! catalog holds by then. The download is a stand-in that looks at the service while it runs.
use super::*;
use crate::product::archive::ArchiveError;
use crate::product::{ArchiveFormat, InstallPlan, InstallSource, ProductPaths, ProductPlatform};
use crate::testkit::TempDir;
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::Ordering;

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

/// A program of this system that answers `--version`.
fn program() -> Vec<u8> {
    if cfg!(windows) {
        std::fs::read(r"C:\Windows\System32\curl.exe").unwrap()
    } else {
        b"#!/bin/sh\necho 1.0\n".to_vec()
    }
}

fn archive() -> Vec<u8> {
    let program = program();
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_path("tool.exe").unwrap();
    header.set_size(program.len() as u64);
    header.set_mode(0o755);
    header.set_entry_type(tar::EntryType::Regular);
    header.set_cksum();
    builder.append(&header, program.as_slice()).unwrap();
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    std::io::Write::write_all(&mut encoder, &builder.into_inner().unwrap()).unwrap();
    encoder.finish().unwrap()
}

fn plan(bytes: &[u8]) -> InstallPlan {
    InstallPlan {
        id: "llama-cpp".into(),
        backend: "llama-cpp".into(),
        label: "llama.cpp".into(),
        version: "1.0".into(),
        platform: ProductPlatform::current(),
        architecture: std::env::consts::ARCH.into(),
        source: InstallSource::Archive {
            url: "https://downloads.example.invalid/tool.tar.gz".into(),
            sha256: hex::encode(Sha256::digest(bytes)),
            format: ArchiveFormat::TarGz,
            executable: PathBuf::from("tool.exe"),
            required_files: Vec::new(),
            strip_components: 0,
        },
        validation_args: vec!["--version".into()],
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: None,
    }
}

/// Installs a build while `meanwhile` runs in the middle of its download; the catalog after it.
fn install_while(meanwhile: fn(&ProductService)) -> String {
    let temp = TempDir::new("install-lock");
    let paths = ProductPaths::from_root(temp.join("app"));
    let bytes = archive();
    let plan = plan(&bytes);
    let seen: Arc<OnceLock<ProductService>> = Arc::default();
    let ran = Arc::new(AtomicBool::new(false));
    let (service_of, runs) = (Arc::clone(&seen), Arc::clone(&ran));
    let service = ProductService::open_with_validator(
        paths.clone(),
        "unused-control-binary".into(),
        Arc::new(AcceptAll),
    )
    .unwrap()
    .with_archive_fetch(Arc::new(move |_url, destination, _job| {
        meanwhile(service_of.get().expect("the service was handed in"));
        runs.store(true, Ordering::SeqCst);
        std::fs::write(destination, &bytes).map_err(ArchiveError::from)
    }));
    assert!(seen.set(service.clone()).is_ok());
    let job = service.inner.jobs.create("install", temp.join("job.log"));

    service
        .install_runtime(&service.binding(), &plan, &job)
        .unwrap();

    assert!(ran.load(Ordering::SeqCst), "the download ran");
    assert!(paths.runtimes.join("llama-cpp/1.0/tool.exe").is_file());
    std::fs::read_to_string(&paths.catalog).unwrap()
}

#[test]
fn a_model_can_be_loaded_and_unloaded_while_an_engine_downloads() {
    install_while(|service| {
        assert!(
            service.inner.operation_lock.try_lock_recover().is_some(),
            "the download holds the lock of the lifecycle requests"
        );
        assert!(service.inner.install_lock.try_lock_recover().is_none());
    });
}

#[test]
fn what_the_catalog_got_during_the_download_is_still_there_after_the_install() {
    let catalog = install_while(|service| {
        let path = service.catalog_path();
        let mut text = std::fs::read_to_string(&path).unwrap_or_default();
        text.push_str("\n[backends.mine]\nkind = \"llama-cpp\"\nprogram = \"mine\"\n");
        std::fs::write(&path, text).unwrap();
    });

    assert!(catalog.contains("[backends.mine]"), "{catalog}");
    assert!(catalog.contains("[backends.llama-cpp]"), "{catalog}");
}
