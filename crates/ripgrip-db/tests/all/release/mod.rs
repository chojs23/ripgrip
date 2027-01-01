//! A release on a small server, made by the script that makes the real ones.

#[cfg(unix)]
use std::{env, path::PathBuf};
use std::{
    fs,
    io::{BufRead as _, BufReader, Write as _},
    net::TcpListener,
    path::Path,
    process::Command,
    thread,
};

#[cfg(unix)]
use ripgrip_db::update::Place;

fn run(program: &str, args: &[&str]) {
    let done = Command::new(program).args(args).output().unwrap();
    assert!(done.status.success(), "{program}: {}", String::from_utf8_lossy(&done.stderr));
}

/// Serves the files of `release` as GitHub does. Returns the address and the public key.
pub fn publish(version: &str, release: &Path) -> (String, String) {
    let key = release.with_file_name("key");
    let [folder, key_path] = [release, &key].map(|path| path.to_str().unwrap());
    run("ssh-keygen", &["-q", "-t", "ed25519", "-N", "", "-f", key_path]);
    let python = if cfg!(windows) { "python" } else { "python3" };
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../packaging/update-feed.py");
    run(python, &[script, version, folder, key_path]);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let release = release.to_owned();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
            let request = lines.next().unwrap_or_default();
            lines.take_while(|line| !line.is_empty()).for_each(drop);
            let path = request.split(' ').nth(1).unwrap_or_default();
            let name = path.rsplit('/').next().unwrap();
            let head = match path.strip_prefix("/latest/download/") {
                Some(name) => format!("302 Found\r\nLocation: http://{}/files/{name}", stream.local_addr().unwrap()),
                None => "200 OK".to_owned(),
            };
            let body = if head.starts_with("200") { fs::read(release.join(name)).unwrap() } else { Vec::new() };
            let length = body.len();
            write!(stream, "HTTP/1.1 {head}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n").unwrap();
            let _ = stream.write_all(&body);
        }
    });
    (address, fs::read_to_string(key.with_extension("pub")).unwrap())
}

/// Makes the package of a version for this system. Returns the program in an app that has it installed, and that app.
#[cfg(unix)]
pub fn package(version: &str, release: &Path, installed: &Path) -> (PathBuf, Place) {
    let arch = env::consts::ARCH;
    fs::create_dir(installed).unwrap();
    if cfg!(target_os = "macos") {
        let new = release.with_file_name("new");
        for (folder, version) in [(&*new, version), (installed, "0.1.0")] {
            let programs = folder.join("ripgrip.app/Contents/MacOS");
            fs::create_dir_all(&programs).unwrap();
            fs::write(programs.join("ripgrip"), version).unwrap();
        }
        let image = release.join(format!("ripgrip-macos-{arch}.dmg"));
        let paths = [new.to_str().unwrap(), image.to_str().unwrap()];
        run("/usr/bin/hdiutil", &["create", "-quiet", "-volname", "ripgrip", "-srcfolder", paths[0], paths[1]]);
        let app = installed.join("ripgrip.app");
        (app.join("Contents/MacOS/ripgrip"), Place::Bundle(app))
    } else {
        fs::write(release.join(format!("ripgrip-linux-{arch}.AppImage")), version).unwrap();
        let app = installed.join("ripgrip.AppImage");
        fs::write(&app, "0.1.0").unwrap();
        (app.clone(), Place::AppImage(app))
    }
}
