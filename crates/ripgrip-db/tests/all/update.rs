//! A new version of the app comes from a server and is installed.

use std::{
    env, fs,
    io::Write as _,
    process::{Command, Stdio},
};

use ripgrip_db::update::{Channel, Place};
use tokio::sync::watch;
use zip::{ZipWriter, write::SimpleFileOptions};

#[cfg(unix)]
use crate::release::package;
use crate::release::publish;

#[cfg(unix)]
#[tokio::test]
async fn a_newer_version_takes_the_place_of_this_one() {
    let folder = tempfile::tempdir().unwrap();
    let [release, installed] = ["release", "installed"].map(|name| folder.path().join(name));
    fs::create_dir(&release).unwrap();
    let (program, place) = package("0.10.0", &release, &installed);
    let (address, key) = publish("0.10.0", &release);
    let channel = Channel::new(address, &key);

    assert_eq!(channel.check("0.10.0", Some(&place), None).await.unwrap(), None);
    let update = channel.check("0.9.2", Some(&place), None).await.unwrap().unwrap();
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

#[tokio::test]
async fn a_program_without_an_installer_is_replaced_while_it_runs() {
    let folder = tempfile::tempdir().unwrap();
    let [release, installed] = ["release", "installed"].map(|name| folder.path().join(name));
    for folder in [&release, &installed] {
        fs::create_dir(folder).unwrap();
    }
    let archive = format!("ripgrip-{}-{}.zip", env::consts::OS, env::consts::ARCH);
    let mut archive = ZipWriter::new(fs::File::create(release.join(archive)).unwrap());
    for (name, text) in [("licenses/LICENSE", "Apache-2.0"), ("ripgrip.exe", "0.10.0")] {
        archive.start_file(name, SimpleFileOptions::default()).unwrap();
        archive.write_all(text.as_bytes()).unwrap();
    }
    archive.finish().unwrap();
    let (address, key) = publish("0.10.0", &release);

    // Any program that waits for its input will do.
    let shell = if cfg!(windows) { env::var_os("ComSpec").unwrap() } else { "/bin/sh".into() };
    let program = installed.join("ripgrip.exe");
    fs::copy(shell, &program).unwrap();
    let mut running = Command::new(&program).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();

    let place = Place::Program(program.clone());
    let update = Channel::new(address, &key).check("0.9.2", Some(&place), None).await.unwrap().unwrap();
    let (progress, _loaded) = watch::channel(0);
    update.download(place.clone(), None, progress).await.unwrap().install(true).unwrap();
    assert_eq!(fs::read_to_string(&program).unwrap(), "0.10.0");
    assert!(running.try_wait().unwrap().is_none());

    running.kill().unwrap();
    running.wait().unwrap();
    place.tidy();
    assert_eq!(fs::read_dir(&installed).unwrap().count(), 1);
}
