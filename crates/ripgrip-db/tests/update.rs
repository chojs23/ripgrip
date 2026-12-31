//! A new version of the app comes from a server and is installed.

#![cfg(unix)]

mod release;

use std::fs;

use ripgrip_db::update::Channel;
use tokio::sync::watch;

use self::release::{package, publish};

#[tokio::test]
async fn a_newer_version_takes_the_place_of_this_one() {
    let folder = tempfile::tempdir().unwrap();
    let [release, installed] = ["release", "installed"].map(|name| folder.path().join(name));
    fs::create_dir(&release).unwrap();
    let (program, place) = package("0.10.0", &release, &installed);
    let (address, key) = publish("0.10.0", &release);
    let channel = Channel::new(address, &key);

    assert_eq!(channel.check("0.10.0", None).await.unwrap(), None);
    let update = channel.check("0.9.2", None).await.unwrap().unwrap();
    assert_eq!((&*update.version, update.has_package()), ("0.10.0", true));

    let (progress, loaded) = watch::channel(0);
    let ready = update.download(place.clone(), None, progress).await.unwrap();
    assert_eq!(*loaded.borrow(), update.size());
    assert_eq!(fs::read_to_string(&program).unwrap(), "0.1.0");
    ready.install(true).unwrap();
    assert_eq!(fs::read_to_string(&program).unwrap(), "0.10.0");
    place.tidy();
    assert_eq!(fs::read_dir(&installed).unwrap().count(), 1);
}
