use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::FileExt as _;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use aws_lc_rs::digest::{SHA256, digest};
use coldplate_engine::collector::{Collector, Offer, Ready, Step, offer, remove, unfinished};
use coldplate_engine::update::from_store;
use coldplate_ipc::APP_ID;
use coldplate_ipc::collector::{Program, Shelf, hexadecimal, program_name, sums_name};
use coldplate_ipc::package::Kind;
use semver::Version;
use serde_json::json;

const KEY: &str = include_str!("collector/signed/key.pub");
const SEVEN: &str = include_str!("collector/signed/0.7.0.minisig");
const EIGHT: &str = include_str!("collector/signed/0.8.0.minisig");
const OTHER_COMMENT: &str = include_str!("collector/signed/other-comment.minisig");

fn program(version: &str) -> String {
    format!(
        "#!/bin/sh\necho \"{{\\\"version\\\":\\\"{version}\\\",\\\"unfinished\\\":$(cat \"${{0%/*}}/unfinished\")}}\"\n"
    )
}

#[derive(Clone)]
struct Offered {
    version: &'static str,
    signature: &'static str,
    program: String,
    prerelease: bool,
}

fn offered(version: &'static str, signature: &'static str) -> Offered {
    Offered {
        version,
        signature,
        program: program(version),
        prerelease: false,
    }
}

struct StandIn {
    port: u16,
    releases: Arc<Mutex<Option<Vec<Offered>>>>,
    programs: Arc<AtomicUsize>,
}

impl StandIn {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let releases = Arc::new(Mutex::new(None));
        let programs = Arc::new(AtomicUsize::new(0));
        let (served, counted) = (Arc::clone(&releases), Arc::clone(&programs));
        let _ = thread::Builder::new().spawn(move || {
            for stream in listener.incoming().flatten() {
                let releases = served.lock().unwrap().clone();
                let counted = Arc::clone(&counted);
                let _ =
                    thread::Builder::new().spawn(move || answer(stream, port, releases, &counted));
            }
        });
        Self {
            port,
            releases,
            programs,
        }
    }

    fn offer(&self, releases: &[Offered]) {
        *self.releases.lock().unwrap() = Some(releases.to_vec());
    }

    fn stop(&self) {
        *self.releases.lock().unwrap() = None;
    }

    fn collector(&self, folder: &Path) -> Collector {
        let releases = format!("http://127.0.0.1:{}/releases", self.port);
        Collector::new(Shelf::at(folder.join("collector")), &releases, KEY)
    }
}

fn answer(
    mut stream: TcpStream,
    port: u16,
    releases: Option<Vec<Offered>>,
    programs: &AtomicUsize,
) {
    let mut request = String::new();
    let mut lines = BufReader::new(stream.try_clone().unwrap());
    lines.read_line(&mut request).unwrap();
    let mut header = String::from("-");
    while !header.trim().is_empty() {
        header.clear();
        lines.read_line(&mut header).unwrap();
    }
    let Some(releases) = releases else {
        return;
    };
    let path = request.split(' ').nth(1).unwrap();
    let body = if path == "/releases" {
        let releases: Vec<_> = releases
            .iter()
            .map(|release| {
                let parsed = Version::parse(release.version).unwrap();
                let sums = sums_name(&parsed);
                let assets: Vec<_> = [program_name(&parsed), format!("{sums}.minisig"), sums]
                    .iter()
                    .map(|name| {
                        let address = format!("http://127.0.0.1:{port}/{}/{name}", release.version);
                        json!({"name": name, "browser_download_url": address, "size": 1})
                    })
                    .collect();
                json!({
                    "tag_name": format!("v{}", release.version),
                    "prerelease": release.prerelease,
                    "assets": assets,
                })
            })
            .collect();
        json!(releases).to_string()
    } else {
        let (version, name) = path[1..].split_once('/').unwrap();
        let release = releases.iter().find(|one| one.version == version).unwrap();
        if name.ends_with("minisig") {
            release.signature.to_string()
        } else if name.ends_with("SHA256SUMS") {
            let sum = digest(&SHA256, program(version).as_bytes());
            let program = program_name(&Version::parse(version).unwrap());
            format!("{}  {program}\n", hexadecimal(sum.as_ref()))
        } else {
            programs.fetch_add(1, Ordering::Relaxed);
            thread::sleep(std::time::Duration::from_millis(200));
            release.program.clone()
        }
    };
    let length = body.len();
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
    );
}

struct Bench {
    folder: tempfile::TempDir,
    github: StandIn,
    shelf: Shelf,
    collector: Collector,
}

impl Bench {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let github = StandIn::start();
        let collector = github.collector(folder.path());
        let shelf = Shelf::at(folder.path().join("collector"));
        let bench = Self {
            folder,
            github,
            shelf,
            collector,
        };
        fs::create_dir_all(bench.folder.path().join("collector")).unwrap();
        bench.unfinished(false);
        bench
    }

    fn unfinished(&self, on: bool) {
        fs::write(self.shelf.file("unfinished"), on.to_string()).unwrap();
    }

    fn get(&self) -> Result<Ready, String> {
        self.collector.get(|_| {})
    }

    fn versions(&self) -> Vec<String> {
        let versions = self.shelf.versions();
        versions.iter().map(ToString::to_string).collect()
    }
}

#[test]
fn every_package_offers_the_same_collector() {
    const PACKAGE: &str = "COLDPLATE_TEST_PACKAGE";
    if let Ok(package) = std::env::var(PACKAGE) {
        assert_eq!(from_store(), package == "Flatpak");
        let kind = Kind::own().map_or("none", Kind::name);
        assert_eq!(kind, package);
        let known = std::env::consts::ARCH == "x86_64";
        assert_eq!(offer() == Offer::Download, known, "{package}");
        return;
    }
    let own = std::env::current_exe().unwrap();
    let packages: [(&str, &[(&str, &Path)]); 3] = [
        ("none", &[]),
        (
            "AppImage",
            &[("APPIMAGE", &own), ("APPDIR", own.parent().unwrap())],
        ),
        ("Flatpak", &[("FLATPAK_ID", Path::new(APP_ID))]),
    ];
    for (package, set) in packages {
        let mut here = std::process::Command::new(&own);
        for name in ["APPIMAGE", "APPDIR", "FLATPAK_ID"] {
            here.env_remove(name);
        }
        let told = here
            .args(["--exact", "every_package_offers_the_same_collector"])
            .env(PACKAGE, package)
            .envs(set.iter().copied())
            .output()
            .unwrap();
        assert!(told.status.success(), "{package}: {told:?}");
    }
}

#[test]
fn the_collector_starts_without_the_appimages_own_libraries() {
    const INSIDE: &str = "COLDPLATE_TEST_LIBRARIES";
    let own = std::env::current_exe().unwrap();
    let folder = own.parent().unwrap();
    if std::env::var_os(INSIDE).is_none() {
        let libraries = std::env::join_paths([&folder.join("lib"), Path::new("/opt/own")]).unwrap();
        let told = std::process::Command::new(&own)
            .args([
                "--exact",
                "the_collector_starts_without_the_appimages_own_libraries",
            ])
            .env_remove("FLATPAK_ID")
            .env(INSIDE, "1")
            .env("APPIMAGE", &own)
            .env("APPDIR", folder)
            .env("LD_LIBRARY_PATH", libraries)
            .output()
            .unwrap();
        assert!(told.status.success(), "{told:?}");
        return;
    }
    let command = Program::named("/bin/true".into()).command().unwrap();
    let set = |name: &str| {
        command
            .get_envs()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.map(|value| value.to_owned()))
    };
    assert_eq!(set("LD_LIBRARY_PATH"), Some(Some("/opt/own".into())));
    for name in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        assert_eq!(set(name), Some(None), "{name}");
    }
}

#[test]
fn in_a_flatpak_each_start_the_window_waits_for_has_its_own_folder() {
    const INSIDE: &str = "COLDPLATE_TEST_OWN_FOLDER";
    let own = std::env::current_exe().unwrap();
    let Some(base) = std::env::var_os(INSIDE) else {
        for flatpak in [true, false] {
            let base = tempfile::tempdir().unwrap();
            let mut here = std::process::Command::new(&own);
            here.args([
                "--exact",
                "in_a_flatpak_each_start_the_window_waits_for_has_its_own_folder",
            ]);
            here.env_remove("FLATPAK_ID")
                .env("TMPDIR", base.path())
                .env(INSIDE, base.path());
            if flatpak {
                here.env("FLATPAK_ID", APP_ID);
            }
            let told = here.output().unwrap();
            assert!(told.status.success(), "{flatpak}: {told:?}");
        }
        return;
    };
    let base = Path::new(&base);
    let image = base.join("collector.AppImage");
    fs::copy(&own, &image).unwrap();
    let file = fs::File::options().write(true).open(&image).unwrap();
    file.write_all_at(b"AI\x02", 8).unwrap();
    drop(file);
    let folders = || fs::read_dir(base).unwrap().count() - 1;
    let program = Program::named(image);
    let start = || {
        let (command, folder) = program.command_apart().unwrap();
        let set = command.get_envs().find(|(name, _)| *name == "TMPDIR");
        (set.map(|(_, path)| path.unwrap().to_owned()), folder)
    };
    let (first, second) = (start(), start());
    if std::env::var_os("FLATPAK_ID").is_none() {
        assert!(first.0.is_none() && second.0.is_none() && folders() == 0);
        return;
    }
    let (one, two) = (first.0.unwrap(), second.0.unwrap());
    fs::write(Path::new(&one).join("unpacked"), "").unwrap();
    fs::write(Path::new(&two).join("unpacked"), "").unwrap();
    assert_eq!(program.unfinished(), None);
    assert_eq!(folders(), 2);
    drop(first.1);
    assert!(!Path::new(&one).exists() && Path::new(&two).join("unpacked").exists());
    drop(second.1);
    assert_eq!(folders(), 0);
}

#[test]
fn a_signed_release_is_downloaded_once_and_a_newer_one_replaces_it() {
    let bench = Bench::new();
    bench.github.offer(&[offered("0.7.0", SEVEN)]);
    let mut steps = Vec::new();
    let ready = bench
        .collector
        .get(|step| steps.push(step))
        .unwrap_or_else(|problem| panic!("{problem}"));
    let seven = Version::new(0, 7, 0);
    assert!(steps.contains(&Step::Downloading(seven.clone(), 100)));
    assert_eq!((&ready.version, &ready.problem), (&Some(seven), &None));
    assert_eq!(ready.program.unfinished(), Some(false));
    drop(ready);
    bench.get().unwrap();
    assert_eq!(bench.github.programs.load(Ordering::Relaxed), 1);
    let mut trial = offered("0.9.0", EIGHT);
    trial.prerelease = true;
    let releases = [offered("0.7.0", SEVEN), trial, offered("0.8.0", EIGHT)];
    bench.github.offer(&releases);
    let ready = bench.get().unwrap();
    assert_eq!(ready.version, Some(Version::new(0, 8, 0)));
    assert_eq!(bench.versions(), ["0.8.0"]);
    bench.github.offer(&[offered("0.7.0", SEVEN)]);
    assert_eq!(bench.get().unwrap().version, Some(Version::new(0, 8, 0)));
    assert_eq!(bench.versions(), ["0.8.0"]);
}

#[test]
fn checking_leaves_the_download_alone_until_update_is_chosen() {
    let bench = Bench::new();
    bench.github.offer(&[offered("0.7.0", SEVEN)]);
    bench.get().unwrap();
    assert!(bench.collector.available().unwrap().is_none());
    bench.github.offer(&[offered("0.8.0", EIGHT)]);
    let update = bench.collector.available().unwrap().unwrap();
    assert_eq!(bench.versions(), ["0.7.0"]);
    assert_eq!(bench.github.programs.load(Ordering::Relaxed), 1);

    bench.github.stop();
    assert!(bench.collector.available().is_err());
    assert!(bench.collector.update(&update, |_| {}).is_err());
    assert_eq!(bench.versions(), ["0.7.0"]);

    bench.github.offer(&[offered("0.8.0", EIGHT)]);
    let ready = bench.collector.update(&update, |_| {}).unwrap();
    assert_eq!(ready.version, Some(Version::new(0, 8, 0)));
    assert!(bench.collector.available().unwrap().is_none());
    assert_eq!(bench.versions(), ["0.8.0"]);
}

#[test]
fn a_release_that_fails_a_check_is_never_kept() {
    let bench = Bench::new();
    let mut altered = offered("0.7.0", SEVEN);
    altered.program.push_str("echo altered\n");
    for (release, reason) in [
        (offered("0.7.0", EIGHT), "is not signed with"),
        (offered("0.8.0", OTHER_COMMENT), "is signed for something"),
        (altered, "does not match its checksum"),
    ] {
        bench.github.offer(&[release]);
        let problem = bench.get().unwrap_err();
        assert!(problem.contains(reason), "{problem}");
        assert!(bench.versions().is_empty());
        assert!(
            !fs::read_dir(bench.folder.path().join("collector"))
                .unwrap()
                .flatten()
                .any(|entry| entry
                    .path()
                    .extension()
                    .is_some_and(|end| end == "download"))
        );
    }
    bench.github.offer(&[offered("0.7.0", SEVEN)]);
    bench.get().unwrap();
    bench.github.offer(&[offered("0.8.0", OTHER_COMMENT)]);
    let ready = bench.get().unwrap();
    assert_eq!(ready.version, Some(Version::new(0, 7, 0)));
    assert!(ready.problem.unwrap().contains("is signed for something"));
}

#[test]
fn without_github_the_copy_on_disk_starts_unless_it_was_changed() {
    let bench = Bench::new();
    assert!(bench.get().unwrap_err().contains("GitHub"));
    bench.github.offer(&[offered("0.7.0", SEVEN)]);
    bench.get().unwrap();
    bench.github.stop();
    let ready = bench.get().unwrap();
    assert_eq!(ready.version, Some(Version::new(0, 7, 0)));
    assert!(ready.problem.unwrap().contains("GitHub"));
    drop(ready.program);
    let version = Version::new(0, 7, 0);
    let program = bench.shelf.file(&program_name(&version));
    fs::write(&program, "#!/bin/sh\n").unwrap();
    assert!(bench.get().unwrap_err().contains("no longer matches"));
    bench.github.offer(&[offered("0.7.0", SEVEN)]);
    assert_eq!(bench.get().unwrap().problem, None);
}

#[test]
fn two_windows_download_one_file() {
    let bench = Bench::new();
    bench.github.offer(&[offered("0.7.0", SEVEN)]);
    let other = bench.github.collector(bench.folder.path());
    thread::scope(|scope| {
        let first = scope.spawn(|| bench.get().unwrap().version);
        let second = scope.spawn(|| other.get(|_| {}).unwrap().version);
        assert_eq!(first.join().unwrap(), second.join().unwrap());
    });
    assert_eq!(bench.github.programs.load(Ordering::Relaxed), 1);
}

#[test]
fn a_file_an_unfinished_test_or_an_open_collector_needs_stays() {
    let bench = Bench::new();
    let shelf = &bench.shelf;
    bench.github.offer(&[offered("0.7.0", SEVEN)]);
    bench.get().unwrap();
    bench.unfinished(true);
    bench.github.offer(&[offered("0.8.0", EIGHT)]);
    bench.get().unwrap();
    assert_eq!(bench.versions(), ["0.7.0", "0.8.0"]);
    assert!(remove(shelf).unwrap_err().contains("did not finish"));
    bench.unfinished(false);
    let open = shelf.open(&Version::new(0, 7, 0)).unwrap();
    bench.get().unwrap();
    assert_eq!(bench.versions(), ["0.7.0", "0.8.0"]);
    assert!(remove(shelf).unwrap_err().contains("still running"));
    drop(open);
    let mut elsewhere = std::process::Command::new("sleep")
        .arg("60")
        .env(
            "APPIMAGE",
            shelf.file("Coldplate-Collect-0.7.0-x86_64.AppImage"),
        )
        .spawn()
        .unwrap();
    bench.get().unwrap();
    assert_eq!(bench.versions(), ["0.7.0", "0.8.0"]);
    assert!(remove(shelf).unwrap_err().contains("still running"));
    elsewhere.kill().unwrap();
    elsewhere.wait().unwrap();
    shelf.set_waits(true);
    assert_eq!(unfinished(shelf), Some(false));
    assert!(!shelf.waits());
    bench.get().unwrap();
    assert_eq!(bench.versions(), ["0.8.0"]);
    remove(shelf).unwrap();
    assert!(bench.versions().is_empty());
}
