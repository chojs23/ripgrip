//! Newer versions of the app: whether there is one, and how it takes the place of this one.
//!
//! The releases are at GitHub. Each has a file [`FEED`] that names its version and the packages for all systems, with
//! their hashes. The makers of the app sign that file with a key that is not at GitHub, so whoever gets in there can
//! still not bring a program to the computers of others. The app has no certificate of Apple or Microsoft that would
//! do the same.
//!
//! A check sends nothing about the user or this computer.

mod place;
mod signature;

use std::{collections::HashMap, env, path::Path};

use aws_smithy_types::body::SdkBody;
use ring::digest;
use serde::Deserialize;
use tokio::{fs::File, io::AsyncWriteExt as _, sync::watch, task::spawn_blocking};

pub use self::place::{Place, Ready};
use self::signature::PublicKey;
use crate::{DbError, ErrorKind, ProxyLogin, Result, web};

const RELEASES: &str = "https://github.com/chojs23/ripgrip/releases";
const FEED: &str = "update.json";
/// Its private half signs the releases. Without a key here, the app only shows where a newer version is.
const KEY: &str = include_str!("../../../../packaging/update-key.pub");
const LONGEST_FEED: usize = 64 << 10;
/// GitHub needs two: from the newest release to the one with its number, and to the server with the files.
const MOST_REDIRECTS: usize = 5;

/// Where new versions come from.
#[derive(Clone)]
pub struct Channel {
    releases: String,
    key: Option<PublicKey>,
}

/// A version that is newer than this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub version: String,
    /// What is new in it, and all its files.
    pub page: String,
    /// `None` if the app cannot replace itself with it.
    package: Option<Package>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Package {
    address: String,
    file: FeedFile,
}

/// The feed is in one piece with its signature, so that they always fit each other.
#[derive(Deserialize)]
struct Signed {
    feed: String,
    signature: String,
}

#[derive(Deserialize)]
struct Feed {
    version: String,
    /// By their systems, such as `macos-aarch64`. Windows has another one without the installer.
    files: HashMap<String, FeedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
struct FeedFile {
    name: String,
    size: u64,
    sha256: String,
}

impl Channel {
    /// The releases of this app.
    pub fn official() -> Self {
        // To try an update without a release.
        if cfg!(debug_assertions)
            && let (Ok(releases), Ok(key)) = (env::var("RIPGRIP_RELEASES"), env::var("RIPGRIP_UPDATE_KEY"))
        {
            return Self::new(releases, &key);
        }
        Self::new(RELEASES.to_owned(), KEY)
    }

    /// `key` is a public one of `ssh-keygen`.
    pub fn new(releases: String, key: &str) -> Self {
        Self { releases, key: PublicKey::read(key) }
    }

    /// Looks for a version that is newer than `current`, and for its package for `place`.
    pub async fn check(
        &self,
        current: &str,
        place: Option<&Place>,
        proxy: Option<&ProxyLogin>,
    ) -> Result<Option<Update>> {
        let response = get(format!("{}/latest/download/{FEED}", self.releases), proxy).await?;
        if response.status == 404 {
            return Err(problem("There is no release of ripgrip yet"));
        }
        let Signed { feed, signature } = serde_json::from_slice(&response.whole(LONGEST_FEED).await?)?;
        if self.key.as_ref().is_some_and(|key| !key.has_signed(feed.as_bytes(), &signature)) {
            return Err(problem("The update is not signed by the makers of ripgrip"));
        }
        let Feed { version, mut files } = serde_json::from_str(&feed)?;
        if numbers(&version) <= numbers(current) {
            return Ok(None);
        }
        let file = place.and_then(|place| files.remove(&place.package()));
        let file = file.filter(|file| self.key.is_some() && is_plain(&file.name));
        let package =
            file.map(|file| Package { address: format!("{}/download/v{version}/{}", self.releases, file.name), file });
        Ok(Some(Update { page: format!("{}/tag/v{version}", self.releases), version, package }))
    }
}

impl Update {
    /// Whether the app can replace itself with this version.
    pub fn has_package(&self) -> bool {
        self.package.is_some()
    }

    /// How large the download is, in bytes.
    pub fn size(&self) -> u64 {
        self.package.as_ref().map_or(0, |package| package.file.size)
    }

    /// Gets the package and unpacks it next to `place`. Nothing changes there before [`Ready::install`].
    ///
    /// `loaded` counts the bytes. It ends when nobody listens there any more.
    pub async fn download(
        &self,
        place: Place,
        proxy: Option<&ProxyLogin>,
        loaded: watch::Sender<u64>,
    ) -> Result<Ready> {
        let Some(Package { address, file }) = &self.package else {
            return Err(problem("There is no package for this system"));
        };
        let path = place.new_folder()?.join(&file.name);
        tokio::select! {
            saved = save(address, file, &path, proxy, &loaded) => saved?,
            () = loaded.closed() => return Err(DbError::new(ErrorKind::Cancelled, "Stopped")),
        }
        spawn_blocking(move || place.unpack(path)).await.map_err(|error| problem(&error.to_string()))?
    }
}

/// Follows the server to where the file is.
async fn get(mut address: String, proxy: Option<&ProxyLogin>) -> Result<web::Response> {
    for _ in 0..=MOST_REDIRECTS {
        if !web::is_safe(&address) {
            return Err(problem("The update is at an address that is not safe"));
        }
        let mut request = web::request("GET", &address, SdkBody::empty())?;
        request.headers_mut().insert("user-agent", "ripgrip");
        let response = web::send(&address, request, proxy).await?;
        match &response.location {
            Some(next) if (300..400).contains(&response.status) => address = next.clone(),
            _ => return Ok(response),
        }
    }
    Err(problem("The server of the update leads nowhere"))
}

async fn save(
    address: &str,
    file: &FeedFile,
    path: &Path,
    proxy: Option<&ProxyLogin>,
    loaded: &watch::Sender<u64>,
) -> Result<()> {
    let mut response = get(address.to_owned(), proxy).await?;
    if !response.is_success() {
        return Err(problem(&format!("The update could not be downloaded: HTTP {}", response.status)));
    }
    let (mut saved, mut hash) = (File::create(path).await?, digest::Context::new(&digest::SHA256));
    let mut size = 0;
    while let Some(part) = response.part().await? {
        let part = part.as_ref();
        size += part.len() as u64;
        // A longer one must not fill the disk.
        if size > file.size {
            break;
        }
        hash.update(part);
        saved.write_all(part).await?;
        loaded.send_replace(size);
    }
    saved.sync_all().await?;
    let hash: String = hash.finish().as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
    match size == file.size && hash.eq_ignore_ascii_case(&file.sha256) {
        true => Ok(()),
        false => Err(problem("The downloaded update is damaged")),
    }
}

/// Such as `[0, 12, 3]`. What is no version comes before all others.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let numbers = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(numbers)
}

/// Whether it cannot lead to another folder.
fn is_plain(name: &str) -> bool {
    !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

fn problem(text: &str) -> DbError {
    DbError::new(ErrorKind::Io, text)
}
