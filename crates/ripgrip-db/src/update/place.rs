//! Where this app is on the disk, and how another version gets there.

use std::{
    env,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use zip::ZipArchive;

use super::problem;
use crate::Result;

/// What a new version replaces. A package of a Linux distribution is not among them, as only its package manager can
/// do that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// The folder of the app, on macOS.
    Bundle(PathBuf),
    /// The one file that is the app, on Linux.
    AppImage(PathBuf),
    /// Where the installer has put it, on Windows.
    Installed(Users),
    /// The one file that is the app, on Windows without the installer.
    Program(PathBuf),
}

/// Whom the installer has installed the app for. The next one has to be told, or there are two of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Users {
    One,
    /// Windows asks for an administrator.
    All,
}

/// A new version that only has to take the place of this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    place: Place,
    /// The new app, or its installer.
    new: PathBuf,
}

impl Place {
    /// `None` if the app cannot replace itself, for example as it still is in its disk image.
    pub fn current() -> Option<Self> {
        let program = env::current_exe().ok()?;
        let place = if cfg!(target_os = "macos") {
            let app = program.ancestors().nth(3).filter(|app| app.extension().is_some_and(|end| end == "app"));
            Self::Bundle(app?.to_owned())
        } else if cfg!(windows) {
            let is_for_all = env::var_os("ProgramFiles").is_some_and(|programs| program.starts_with(programs));
            match program.with_file_name("unins000.exe").is_file() {
                true => Self::Installed(if is_for_all { Users::All } else { Users::One }),
                false => Self::Program(program),
            }
        } else {
            // Other AppImages start their programs with these variables too.
            let folder = env::var_os("APPDIR").filter(|folder| program.starts_with(folder));
            Self::AppImage(folder.and(env::var_os("APPIMAGE"))?.into())
        };
        place.is_open().then_some(place)
    }

    fn is_open(&self) -> bool {
        match self {
            Self::Bundle(path) | Self::AppImage(path) | Self::Program(path) => {
                path.parent().is_some_and(|folder| tempfile::tempfile_in(folder).is_ok())
            }
            Self::Installed(_) => true,
        }
    }

    /// What a release calls the package for it.
    pub(super) fn package(&self) -> String {
        let kind = if matches!(self, Self::Program(_)) { "-zip" } else { "" };
        format!("{}-{}{kind}", env::consts::OS, env::consts::ARCH)
    }

    /// Next to the app, because only on the same disk one takes the place of the other in one step.
    fn folder(&self) -> PathBuf {
        match self {
            Self::Bundle(path) | Self::AppImage(path) | Self::Program(path) => path.with_file_name(".ripgrip-update"),
            Self::Installed(_) => env::temp_dir().join("ripgrip-update"),
        }
    }

    pub(super) fn new_folder(&self) -> Result<PathBuf> {
        let folder = self.folder();
        self.tidy();
        #[cfg(windows)]
        fs::create_dir(&folder)?;
        // Nobody else may change what is in there.
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(&folder)?;
        Ok(folder)
    }

    /// Removes what is left of an update, such as the version before it.
    pub fn tidy(&self) {
        let _ = fs::remove_dir_all(self.folder());
    }

    pub(super) fn unpack(self, package: PathBuf) -> Result<Ready> {
        let new = match &self {
            Self::Bundle(_) => copy_from_image(&package),
            Self::Program(_) => take_from_archive(&package),
            Self::AppImage(_) => {
                #[cfg(unix)]
                fs::set_permissions(&package, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
                Ok(package)
            }
            Self::Installed(_) => Ok(package),
        };
        let new = new.map_err(|error| problem(&format!("The update could not be unpacked: {error}")))?;
        Ok(Ready { place: self, new })
    }
}

impl Ready {
    /// What to start after [`Self::install`]. `None` if the installer does that.
    pub fn restarts_from(&self) -> Option<&Path> {
        match &self.place {
            Place::Bundle(path) | Place::AppImage(path) | Place::Program(path) => Some(path),
            Place::Installed(_) => None,
        }
    }

    /// Has to be the last thing that the app does. The app that runs is not changed by it, and the installer waits for
    /// its end.
    ///
    /// `starts` is whether the installer starts the new version. The other systems leave that to the caller.
    pub fn install(&self, starts: bool) -> Result<()> {
        let replaced = match &self.place {
            // Nobody can delete or overwrite a program that runs on Windows, but it can be moved.
            Place::Bundle(app) | Place::Program(app) => {
                let old = self.new.with_file_name("old");
                fs::rename(app, &old).and_then(|()| {
                    fs::rename(&self.new, app).inspect_err(|_| {
                        let _ = fs::rename(&old, app);
                    })
                })
            }
            Place::AppImage(app) => fs::rename(&self.new, app),
            Place::Installed(users) => {
                // The first shows how far it is, for somebody who waits.
                let (window, start) = if starts { ("/SILENT", "/START=1") } else { ("/VERYSILENT", "/START=0") };
                let users = if *users == Users::All { "/ALLUSERS" } else { "/CURRENTUSER" };
                let others = ["/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"];
                Command::new(&self.new).args([window, start, users]).args(others).spawn().map(drop)
            }
        };
        replaced.map_err(|error| problem(&format!("ripgrip could not be replaced: {error}")))
    }
}

/// Copies the app out of the disk image, next to that. Returns where it is.
fn copy_from_image(image: &Path) -> io::Result<PathBuf> {
    let disk = image.with_file_name("disk");
    // The hash of the whole image was right, so there is no need for its own.
    let options = ["attach", "-quiet", "-nobrowse", "-readonly", "-noverify", "-noautoopen", "-mountpoint"];
    run(Command::new("/usr/bin/hdiutil").args(options).arg(&disk).arg(image))?;
    let app = image.with_file_name("ripgrip.app");
    let copied = run(Command::new("/usr/bin/ditto").arg(disk.join("ripgrip.app")).arg(&app));
    let _ = run(Command::new("/usr/bin/hdiutil").args(["detach", "-quiet", "-force"]).arg(&disk));
    copied.and_then(|()| fs::remove_file(image)).map(|()| app)
}

/// Takes the program out of the archive, next to that. Returns where it is.
fn take_from_archive(archive: &Path) -> io::Result<PathBuf> {
    let program = archive.with_file_name("ripgrip.exe");
    let mut files = ZipArchive::new(File::open(archive)?)?;
    let mut new = File::create(&program)?;
    io::copy(&mut files.by_name("ripgrip.exe")?, &mut new)?;
    new.sync_all()?;
    Ok(program)
}

fn run(command: &mut Command) -> io::Result<()> {
    let done = command.stdin(Stdio::null()).output()?;
    match done.status.success() {
        true => Ok(()),
        false => Err(io::Error::other(String::from_utf8_lossy(&done.stderr).trim().to_owned())),
    }
}
