//! The picture reader of an engine whose launch template names it (`VisionSwitch::ProjectorInTemplate`,
//! Edge0): what a start that states images needs, and what it writes before the spawn.
//!
//! `edge0-infer serve` takes no word for images. Its engine reads a picture when the engine's launch
//! template (`edge0-strata/edge0/models/edge0-145b.json`, `edge0-120b.json`) holds a `vision`
//! object, `{exe, mmproj, model, gpu, max_tokens}`: it then starts the reader program before the
//! model. A template with the object reads pictures for every start of its model, a template without
//! it for none, and rows differ (on, off, a folder with no reader file), so the object follows the
//! launch:
//!
//! - [`check`] runs with the other checks of a start (`launcher::validate_launch`), before the
//!   running model stops, and refuses a start that states images when the reader program of the
//!   install or the row's `mmproj` file is not there, in words that name the way out. It also reads
//!   and parses every template [`apply`] will edit, so that a template that cannot be used refuses
//!   the start while the running model is still there; [`apply`] meets the same faults only if a
//!   template changed in between.
//! - [`apply`] runs right before the spawn (the supervisor's `spawn_backend_process`, and `ib
//!   launch`): every template the engine declares that exists holds the object of this launch, or no
//!   `vision` key when the launch states no images. A preview (`ib dry-run`, the plan of a profile)
//!   calls neither, so it writes nothing.
//!
//! The write is one edit of the template's JSON: parse with `serde_json` (its object keeps the
//! key order), set or remove the one `vision` key, write the file atomically with two-space indent as
//! upstream's. A template that already is as wanted is not written. All paths in the object are
//! absolute and, on Windows, the program is `strata-vision.exe`.
//!
//! Only a runtime the product installed is written, which is the one whose program sits below the
//! product's `runtimes` folder (`platform::paths::data_root_in`), and never one whose launch states
//! its own engine directory (`--strata-dir`): an adopted install and a checkout are the person's,
//! and a person who wants images there puts the `vision` object into their own template. Neither
//! [`check`] nor [`apply`] does anything for them, except that [`apply`] says in one line on
//! standard error, for a launch that states images, that it left the template alone and why.
//! [`missing_program`] is the same judgement for the images switch of the product, so that the
//! switch and the start refuse the same installs for the same reader program.
//!
//! The template is the engine directory's, shared by every start of that install, so [`apply`] must
//! run under the same lock as the spawn it belongs to. It does: the supervisor calls it from
//! `spawn_backend_process`, inside `spawn_launch_command(&mut self)`, which every start reaches
//! through `start_plan`, and every route that starts or switches a model holds the one Supervisor
//! mutex (the documented lifecycle lock of rule 2) for that whole call, from the admission until
//! the child is spawned. The write is one small file under it, as the stat calls of the checks are.
//! `ib launch` is one foreground start by one process and holds no lock.
//!
//! Start at [`check`] and [`apply`]. The tests are in `reader_template/tests.rs`.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::backend_kind::vision::{TemplateReader, VisionSwitch};
use crate::config::Config;
use crate::launch::argv::has_option;
use crate::launch::vision::states_images;
use crate::launch::{LaunchCommand, LaunchError};
use crate::platform::exec::is_executable_file;
use crate::platform::fs::{Mode, write_atomic};
use crate::platform::stdio::error_line;

#[cfg(test)]
mod tests;

/// The key of the object in the engine's launch template.
const VISION_KEY: &str = "vision";
/// `edge0-infer serve`'s option for an engine directory of its own, which no start of the product
/// states for an install it made.
const OWN_ENGINE_DIR: &str = "--strata-dir";

/// What a launch is judged against besides its command: where the product keeps the runtimes it
/// installs (`None` when the environment names no data root) and what a program's file name ends
/// with on this system.
pub(super) struct Host {
    pub(super) runtimes: Option<PathBuf>,
    pub(super) exe_suffix: &'static str,
}

impl Host {
    fn this() -> Self {
        Self {
            runtimes: product_runtimes(),
            exe_suffix: std::env::consts::EXE_SUFFIX,
        }
    }
}

/// The `runtimes` folder of the product's data root, as this process's environment names it.
#[cfg(not(test))]
fn product_runtimes() -> Option<PathBuf> {
    use crate::platform::paths::{RUNTIMES_LEAF, data_root_in};
    data_root_in(|name| std::env::var_os(name))
        .ok()
        .map(|root| root.join(RUNTIMES_LEAF))
}

#[cfg(test)]
thread_local! {
    /// The `runtimes` folder a test names for its own thread ([`use_runtimes`]); none otherwise, so
    /// a test never reads the person's real data root.
    static TEST_RUNTIMES: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
fn product_runtimes() -> Option<PathBuf> {
    TEST_RUNTIMES.with(|slot| slot.borrow().clone())
}

/// For a test that starts a launch through the supervisor, whose spawn asks [`apply`] with the
/// process's own surroundings: until the guard drops, `folder` is the product's `runtimes` folder
/// on this thread.
#[cfg(all(test, unix))]
pub(crate) fn use_runtimes(folder: &Path) -> RuntimesGuard {
    TEST_RUNTIMES.with(|slot| *slot.borrow_mut() = Some(folder.to_path_buf()));
    RuntimesGuard
}

/// Ends [`use_runtimes`] when dropped.
#[cfg(all(test, unix))]
pub(crate) struct RuntimesGuard;

#[cfg(all(test, unix))]
impl Drop for RuntimesGuard {
    fn drop(&mut self) {
        TEST_RUNTIMES.with(|slot| *slot.borrow_mut() = None);
    }
}

/// The `vision` object of the engine's server config, as `serve/server.py` reads it: the reader
/// program, the reader file, the text model it is started with, whether it runs on the card and the
/// most tokens one picture may take. The field order is the order the file shows.
#[derive(Debug, Serialize)]
pub(super) struct VisionObject {
    pub(super) exe: String,
    pub(super) mmproj: String,
    pub(super) model: String,
    pub(super) gpu: bool,
    pub(super) max_tokens: u32,
}

/// The install a launch starts, when it is the product's to change.
struct Place<'a> {
    command: &'a LaunchCommand,
    reader: &'static TemplateReader,
    /// The engine directory of the install (`<runtime>/edge0-strata`).
    engine_dir: PathBuf,
}

impl Place<'_> {
    fn states_images(&self) -> bool {
        states_images(self.reader, &self.command.args)
    }

    /// The templates of the install, where the engine reads them.
    fn templates(&self) -> impl Iterator<Item = PathBuf> + '_ {
        let dir = &self.engine_dir;
        self.reader
            .templates
            .iter()
            .map(|template| dir.join(template))
    }
}

/// Why an install is not the product's to change.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
enum Foreign {
    #[error("the launch states an engine directory of its own ({OWN_ENGINE_DIR})")]
    OwnEngineDir,
    #[error("the environment names no data directory for the runtimes the product installs")]
    NoDataRoot,
    #[error(
        "{} is not below the product's runtimes folder {}",
        .program.display(),
        .runtimes.display()
    )]
    Outside { program: PathBuf, runtimes: PathBuf },
}

/// The engine directory of the install that starts `program` with `args`, when it is the product's
/// to change: its program sits below the product's `runtimes` folder, and the launch states no
/// engine directory of its own. The one derivation of the folder, for the launcher and for the
/// product's switch.
fn engine_dir_of(
    reader: &TemplateReader,
    program: &Path,
    args: &[String],
    host: &Host,
) -> Result<PathBuf, Foreign> {
    if has_option(args, OWN_ENGINE_DIR) {
        return Err(Foreign::OwnEngineDir);
    }
    let runtimes = host.runtimes.as_deref().ok_or(Foreign::NoDataRoot)?;
    match program.parent() {
        Some(runtime) if runtime.starts_with(runtimes) => Ok(runtime.join(reader.engine_dir)),
        _ => Err(Foreign::Outside {
            program: program.to_path_buf(),
            runtimes: runtimes.to_path_buf(),
        }),
    }
}

/// The reader program of the install whose engine directory is `engine_dir` when it is not there
/// as a program to run: the one test of "the program is there", with the suffix the system gives a
/// program.
fn absent_program(reader: &TemplateReader, engine_dir: &Path, exe_suffix: &str) -> Option<PathBuf> {
    let program = reader.program_in(engine_dir, exe_suffix);
    (!is_executable_file(&program)).then_some(program)
}

/// The reader an engine names in its launch template; `None` for an engine that names none.
fn template_reader(command: &LaunchCommand) -> Option<&'static TemplateReader> {
    match command.backend.capabilities().vision {
        VisionSwitch::ProjectorInTemplate(reader) => Some(reader),
        _ => None,
    }
}

/// The place of `command`'s install, or why it is not the product's to change; `None` for an
/// engine whose reader is not named in a launch template.
fn place_of<'a>(command: &'a LaunchCommand, host: &Host) -> Option<Result<Place<'a>, Foreign>> {
    let reader = template_reader(command)?;
    let engine_dir = engine_dir_of(reader, &command.program, &command.args, host);
    Some(engine_dir.map(|engine_dir| Place {
        command,
        reader,
        engine_dir,
    }))
}

/// The reader program that the install of `program` lacks for a start with `args`: `None` when it
/// is there, and for an install that is not the product's to check (a row that states
/// `--strata-dir`, an adopted runtime, a program outside `runtimes`), which `check` leaves alone as
/// well. The images switch asks this before it writes images into a row, so that it refuses what
/// the start would refuse and tells nobody to reinstall what the product did not install.
pub(crate) fn missing_program(
    reader: &TemplateReader,
    program: &Path,
    args: &[String],
    runtimes: &Path,
) -> Option<PathBuf> {
    let host = Host {
        runtimes: Some(runtimes.to_path_buf()),
        exe_suffix: std::env::consts::EXE_SUFFIX,
    };
    let engine_dir = engine_dir_of(reader, program, args, &host).ok()?;
    absent_program(reader, &engine_dir, host.exe_suffix)
}

/// Refuses a start that states images when the install has no reader program or the row's reader
/// file is not there, and a start whose install has a template that cannot be read or parsed.
/// Stat-level and small-file I/O, like the rest of `validate_launch`, which calls it.
///
/// # Errors
///
/// [`LaunchError::ReaderProgramMissing`] and [`LaunchError::ReaderFileMissing`], the first the
/// install's and the second the row's; [`LaunchError::ReaderTemplateRead`] and
/// [`LaunchError::ReaderTemplateParse`], the faults [`apply`] would meet; the model that is not in
/// the catalog.
pub(crate) fn check(config: &Config, command: &LaunchCommand) -> Result<(), LaunchError> {
    check_in(config, command, &Host::this())
}

pub(super) fn check_in(
    config: &Config,
    command: &LaunchCommand,
    host: &Host,
) -> Result<(), LaunchError> {
    let Some(Ok(place)) = place_of(command, host) else {
        return Ok(());
    };
    if place.states_images() {
        check_reader(config, &place, host)?;
    }
    // `apply` reads and parses these on every start, after the running model has stopped.
    for path in place.templates() {
        edited_template(&path, None, &command.model_key)?;
    }
    Ok(())
}

/// The program of the install and the row's reader file, both there.
fn check_reader(config: &Config, place: &Place<'_>, host: &Host) -> Result<(), LaunchError> {
    let command = place.command;
    let model = config.resolve_model(&command.model_key)?;
    if let Some(program) = absent_program(place.reader, &place.engine_dir, host.exe_suffix) {
        return Err(LaunchError::ReaderProgramMissing {
            model: model.key.clone(),
            engine: command.backend.spec().label,
            program,
        });
    }
    let file = reader_file(config, command)?;
    if !file.is_file() {
        return Err(LaunchError::ReaderFileMissing {
            model: model.key.clone(),
            file,
        });
    }
    Ok(())
}

/// The row's reader file: its `mmproj` under the models folder.
fn reader_file(config: &Config, command: &LaunchCommand) -> Result<PathBuf, LaunchError> {
    let model = config.resolve_model(&command.model_key)?;
    model
        .mmproj_path(&config.settings.model_dir)
        .ok_or_else(|| LaunchError::VisionWithoutProjector {
            engine: command.backend.spec().label,
            model: model.key.clone(),
        })
}

/// Writes the launch's reader into the engine's launch templates: the object of a launch that
/// states images, no `vision` key for one that does not. See the module header for what is written
/// where, and for the lock the caller holds.
///
/// # Errors
///
/// The template that cannot be read, is no JSON object or cannot be written, and the model that is
/// not in the catalog or states images without a reader file.
pub(crate) fn apply(config: &Config, command: &LaunchCommand) -> Result<(), LaunchError> {
    apply_in(config, command, &Host::this())
}

pub(super) fn apply_in(
    config: &Config,
    command: &LaunchCommand,
    host: &Host,
) -> Result<(), LaunchError> {
    let place = match place_of(command, host) {
        None => return Ok(()),
        Some(Err(why)) => {
            say_left_alone(command, &why);
            return Ok(());
        }
        Some(Ok(place)) => place,
    };
    let wanted = if place.states_images() {
        Some(vision_object(config, &place, host)?)
    } else {
        None
    };
    // Every template is read and edited before one is written, so that a template that cannot be
    // used leaves the others as they were.
    let mut pending = Vec::new();
    for path in place.templates() {
        if let Some(text) = edited_template(&path, wanted.as_ref(), &command.model_key)? {
            pending.push((path, text));
        }
    }
    for (path, text) in pending {
        write_atomic(&path, text.as_bytes(), Mode::Private).map_err(|source| {
            LaunchError::ReaderTemplateWrite {
                model: command.model_key.clone(),
                path,
                source,
            }
        })?;
    }
    Ok(())
}

/// The line for a launch that states images on an install that is not the product's to change:
/// nothing is written and the engine will start without the reader unless the person's own
/// template names it, which a person who reads no template cannot tell. `None` for a launch that
/// states no images, which has nothing to say.
fn left_alone_words(command: &LaunchCommand, why: &Foreign) -> Option<String> {
    let reader = template_reader(command)?;
    states_images(reader, &command.args).then(|| {
        format!(
            "[inference-brain] model={} states images, but its engine install is not the \
             product's to change ({why}); its launch template is left as it is, so pictures are \
             read only if that template already names a reader",
            command.model_key
        )
    })
}

fn say_left_alone(command: &LaunchCommand, why: &Foreign) {
    if let Some(words) = left_alone_words(command, why) {
        error_line!("{words}");
    }
}

/// The object of a launch that states images: the reader program of the install, the row's reader
/// file, the skeleton of the model folder the launch names, on the processor.
fn vision_object(
    config: &Config,
    place: &Place<'_>,
    host: &Host,
) -> Result<VisionObject, LaunchError> {
    let model = config.resolve_model(&place.command.model_key)?;
    let folder = config.settings.model_dir.join(&model.file);
    Ok(VisionObject {
        exe: text_of(&place.reader.program_in(&place.engine_dir, host.exe_suffix)),
        mmproj: text_of(&reader_file(config, place.command)?),
        model: text_of(&folder.join(place.reader.text_model)),
        gpu: false,
        max_tokens: place.reader.max_tokens,
    })
}

/// `path` as the absolute text of a JSON string. The catalog's folders are absolute already (a
/// portable catalog is resolved against its own folder when it is loaded) and its text is UTF-8, so
/// the fallbacks name no case that occurs.
fn text_of(path: &Path) -> String {
    std::path::absolute(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .into_owned()
}

/// The text one template is to be rewritten to so that it is as `wanted` says; `None` for a
/// template that is not there and for one that already is as wanted.
fn edited_template(
    path: &Path,
    wanted: Option<&VisionObject>,
    model: &str,
) -> Result<Option<String>, LaunchError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(source) => {
            return Err(LaunchError::ReaderTemplateRead {
                model: model.to_owned(),
                path: path.to_path_buf(),
                source,
            });
        }
    };
    edit(&text, wanted).map_err(|source| LaunchError::ReaderTemplateParse {
        model: model.to_owned(),
        path: path.to_path_buf(),
        source,
    })
}

/// The template `text` with its `vision` key as `wanted` says (the object, or no key), as the text
/// to write; `None` when it already is. The other keys stay as they are and in their order, and
/// the key of a new object comes last.
pub(super) fn edit(
    text: &str,
    wanted: Option<&VisionObject>,
) -> Result<Option<String>, serde_json::Error> {
    let mut template: serde_json::Map<String, serde_json::Value> = serde_json::from_str(text)?;
    let wanted = wanted.map(serde_json::to_value).transpose()?;
    if template.get(VISION_KEY) == wanted.as_ref() {
        return Ok(None);
    }
    match wanted {
        Some(object) => {
            template.insert(VISION_KEY.to_owned(), object);
        }
        None => {
            // `shift_remove`: `remove` of an ordered map moves the last key into the gap.
            template.shift_remove(VISION_KEY);
        }
    }
    let mut edited = serde_json::to_string_pretty(&template)?;
    edited.push('\n');
    Ok(Some(edited))
}
