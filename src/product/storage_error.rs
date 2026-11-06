//! Why a state file of the product could not be read, written or removed. The `Display` text of
//! every variant is the message the storage layer produced before its errors were typed;
//! `storage_error::tests::error_text_is_unchanged` pins each one.
use std::io;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StorageError {
    #[error("private directory {}: {source}", path.display())]
    PrivateDirectory {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("read {}: {source}", path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("write {} atomically: {source}", path.display())]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error(transparent)]
    Serialize(serde_json::Error),
    #[error("parse {}: {source}", path.display())]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
    #[error("resolve managed root {}: {source}", path.display())]
    ResolveRoot {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("resolve managed path {}: {source}", path.display())]
    ResolveTarget {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("refusing to remove a path outside the managed runtime directory")]
    OutsideManagedRoot,
    #[error("inspect {}: {source}", path.display())]
    Inspect {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("remove managed path {}: {source}", path.display())]
    Remove {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_text_is_unchanged() {
        let io = || io::Error::other("denied");
        let path = || PathBuf::from("/data/state.json");
        let invalid = serde_json::from_str::<serde_json::Value>("nope").unwrap_err();
        let invalid_text = invalid.to_string();
        let cases = [
            (
                StorageError::PrivateDirectory {
                    path: path(),
                    source: io(),
                },
                "private directory /data/state.json: denied".to_owned(),
            ),
            (
                StorageError::Read {
                    path: path(),
                    source: io(),
                },
                "read /data/state.json: denied".to_owned(),
            ),
            (
                StorageError::Write {
                    path: path(),
                    source: io(),
                },
                "write /data/state.json atomically: denied".to_owned(),
            ),
            (StorageError::Serialize(invalid), invalid_text.clone()),
            (
                StorageError::Parse {
                    path: path(),
                    source: serde_json::from_str::<serde_json::Value>("nope").unwrap_err(),
                },
                format!("parse /data/state.json: {invalid_text}"),
            ),
            (
                StorageError::ResolveRoot {
                    path: path(),
                    source: io(),
                },
                "resolve managed root /data/state.json: denied".to_owned(),
            ),
            (
                StorageError::ResolveTarget {
                    path: path(),
                    source: io(),
                },
                "resolve managed path /data/state.json: denied".to_owned(),
            ),
            (
                StorageError::OutsideManagedRoot,
                "refusing to remove a path outside the managed runtime directory".to_owned(),
            ),
            (
                StorageError::Inspect {
                    path: path(),
                    source: io(),
                },
                "inspect /data/state.json: denied".to_owned(),
            ),
            (
                StorageError::Remove {
                    path: path(),
                    source: io(),
                },
                "remove managed path /data/state.json: denied".to_owned(),
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }
}
