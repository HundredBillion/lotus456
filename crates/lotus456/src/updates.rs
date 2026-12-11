//! Stable desktop releases are verified and installed per user. The original
//! executable remains the launcher and fallback for every installation.
use eframe::egui;
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

fn stable(tag: &str) -> Option<Version> {
    let version = Version::parse(tag.strip_prefix('v')?).ok()?;
    (version.pre.is_empty() && version.build.is_empty()).then_some(version)
}

pub(crate) fn is_newer(current: &str, candidate: &str) -> bool {
    stable(current)
        .zip(stable(candidate))
        .is_some_and(|(a, b)| b > a)
}

const MAX_BYTES: u64 = 256 * 1024 * 1024;
const EXT: &str = std::env::consts::EXE_SUFFIX;

fn latest_installed(dir: &Path, current: &str) -> Option<PathBuf> {
    let current = stable(current)?;
    let mut candidates: Vec<_> = installed(dir)
        .into_iter()
        .filter(|(v, _)| *v > current)
        .collect();
    candidates.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    candidates
        .into_iter()
        .map(|(_, p)| p)
        .find(|p| verified(p).unwrap_or(false))
}

fn installed(dir: &Path) -> Vec<(Version, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let tag = name.to_str()?.strip_suffix(EXT)?;
            let v = stable(tag)?;
            entry.file_type().ok()?.is_file().then(|| (v, entry.path()))
        })
        .collect()
}

fn receipt(p: &Path) -> PathBuf {
    let mut name = p.as_os_str().to_owned();
    name.push(".sha256");
    name.into()
}

fn verified(path: &Path) -> io::Result<bool> {
    let mut receipt_text = String::new();
    fs::File::open(receipt(path))?
        .take(65)
        .read_to_string(&mut receipt_text)?;
    let file = fs::File::open(path)?;
    if file.metadata()?.len() > MAX_BYTES || receipt_text.len() != 64 {
        return Ok(false);
    }
    let mut hash = Sha256::new();
    io::copy(&mut file.take(MAX_BYTES + 1), &mut hash)?;
    Ok(format!("{:x}", hash.finalize()) == receipt_text)
}

fn stage(
    dir: &Path,
    tag: &str,
    size: u64,
    digest: &str,
    mut body: impl Read,
) -> io::Result<PathBuf> {
    if stable(tag).is_none() || !(1..=MAX_BYTES).contains(&size) {
        return Err(io::Error::other("Invalid update metadata"));
    }
    let mut dirs = fs::DirBuilder::new();
    dirs.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dirs.mode(0o700);
    }
    dirs.create(dir)?;
    let mut staged = tempfile::NamedTempFile::new_in(dir)?;
    let mut hash = Sha256::new();
    let mut count = 0;
    let mut buffer = [0; 64 * 1024];
    loop {
        let n = body.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        count += n as u64;
        if count > size {
            return Err(io::Error::other("Oversized update"));
        }
        hash.update(&buffer[..n]);
        staged.write_all(&buffer[..n])?;
    }
    if count != size || format!("{:x}", hash.finalize()) != digest {
        return Err(io::Error::other("Update verification failed"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staged
            .as_file()
            .set_permissions(fs::Permissions::from_mode(0o700))?;
    }
    staged.as_file().sync_all()?;
    let path = dir.join(format!("{tag}{EXT}"));
    staged.persist(&path)?;
    let mut record = tempfile::NamedTempFile::new_in(dir)?;
    record.write_all(digest.as_bytes())?;
    record.as_file().sync_all()?;
    record.persist(receipt(&path))?;
    Ok(path)
}

const CURRENT: Option<&str> = option_env!("LOTUS456_RELEASE_TAG");
const TARGET: Option<&str> = option_env!("LOTUS456_RELEASE_TARGET");
const REPO: &str = "https://api.github.com/repos/HundredBillion/lotus456";

fn directory() -> io::Result<PathBuf> {
    dirs::data_local_dir()
        .filter(|p| p.is_absolute())
        .zip(TARGET)
        .map(|(p, t)| p.join("lotus456").join("updates").join(t))
        .ok_or_else(|| io::Error::other("Update directory unavailable"))
}

const CHILD: &str = "LOTUS456_UPDATE_HANDOFF";

fn channel() -> Option<(&'static str, &'static str)> {
    static VALUE: std::sync::OnceLock<Option<(&str, &str)>> = std::sync::OnceLock::new();
    *VALUE.get_or_init(|| {
        // A privileged process must never delegate to a user-writable executable.
        #[cfg(unix)]
        let elevated = unsafe {
            libc::geteuid() == 0
                || libc::getuid() != libc::geteuid()
                || libc::getgid() != libc::getegid()
        };
        #[cfg(windows)]
        let elevated = unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 };
        let (tag, target) = CURRENT.zip(TARGET)?;
        (!elevated && stable(tag).is_some()).then_some((tag, target))
    })
}

pub fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

pub fn acknowledge(opened: bool) {
    if is_child() && opened {
        let _ = writeln!(io::stdout().lock(), "Ready {}", CURRENT.unwrap_or(""));
    }
}

fn prune(dir: &Path, active: &Version) {
    let mut older = installed(dir);
    older.retain(|(v, _)| v < active);
    older.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in older.into_iter().skip(1) {
        if receipt(&path).is_file() && fs::remove_file(&path).is_ok() {
            let _ = fs::remove_file(receipt(&path));
        }
    }
}

pub fn start_installed(args: impl IntoIterator<Item = std::ffi::OsString>) -> io::Result<()> {
    let (current, _) =
        channel().ok_or_else(|| io::Error::other("Updates unavailable for this build"))?;
    let dir = directory()?;
    let path = latest_installed(&dir, current)
        .ok_or_else(|| io::Error::other("No verified newer version installed"))?;
    let tag = path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.strip_suffix(EXT))
        .unwrap();
    let mut cmd = Command::new(&path);
    cmd.args(args).env(CHILD, "1");
    wait_for_window(&mut cmd, tag)?;
    prune(&dir, &stable(tag).unwrap());
    Ok(())
}

fn wait_for_window(cmd: &mut Command, tag: &str) -> io::Result<()> {
    use std::io::BufRead;
    use std::process::Stdio;
    let mut child = cmd.stdout(Stdio::piped()).spawn()?;
    let pipe = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let result = io::BufReader::new(pipe.take(256)).read_line(&mut line);
        let _ = tx.send(result.map(|_| line));
    });
    if matches!(rx.recv_timeout(Duration::from_secs(60)), Ok(Ok(line)) if line.trim_end() == format!("Ready {tag}"))
    {
        return Ok(());
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(io::Error::other(
        "The updated window could not open the workbook",
    ))
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    prerelease: bool,
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    id: u64,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone)]
struct Offer {
    tag: String,
    id: u64,
    size: u64,
    digest: String,
}

impl Release {
    fn offer(self, current: &str, target: &str) -> Option<Offer> {
        if self.draft || self.prerelease || !is_newer(current, &self.tag_name) {
            return None;
        }
        let name = format!(
            "lotus456-desktop-{target}{}",
            if target.ends_with("-windows-msvc") {
                ".exe"
            } else {
                ""
            }
        );
        let a = self.assets.into_iter().find(|a| a.name == name)?;
        let digest = a.digest?.strip_prefix("sha256:")?.to_owned();
        if digest.len() != 64
            || !digest.bytes().all(|b| b.is_ascii_hexdigit())
            || !(1..=MAX_BYTES).contains(&a.size)
        {
            return None;
        }
        Some(Offer {
            tag: self.tag_name,
            id: a.id,
            size: a.size,
            digest: digest.to_ascii_lowercase(),
        })
    }
}

fn token_path() -> io::Result<PathBuf> {
    dirs::config_dir()
        .filter(|p| p.is_absolute())
        .map(|p| p.join("lotus456/github-token"))
        .ok_or_else(|| io::Error::other("User configuration directory unavailable"))
}

fn save_token(path: &Path, token: &str) -> io::Result<()> {
    let token = token.trim();
    if token.is_empty()
        || token.len() > 512
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(io::Error::other("Enter a GitHub access token"));
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Invalid credential path"))?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(token.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn request(path: &str, accept: &str) -> Result<ureq::http::Response<ureq::Body>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_global(Some(Duration::from_secs(180)))
        .user_agent("Lotus456-Updater")
        .build()
        .into();
    let mut req = agent.get(format!("{REPO}/{path}")).header("Accept", accept);
    if let Ok(path) = token_path() {
        match fs::File::open(path) {
            Ok(file) => {
                let mut token = String::new();
                file.take(513)
                    .read_to_string(&mut token)
                    .map_err(|_| "Could not read update credential")?;
                if token.len() > 512 {
                    return Err("Invalid update credential".into());
                }
                req = req.header("Authorization", format!("Bearer {}", token.trim()));
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("Could not read update credentials: {e}")),
        }
    }
    req.call()
        .map_err(|e| match e { ureq::Error::StatusCode(401 | 403 | 404) => "GitHub could not grant access to this private release. Check your token or retry later.".into(), other => format!("Update request failed: {other}") })
}

fn check(current: &str, target: &str) -> Result<Option<Offer>, String> {
    let release: Release = request("releases/latest", "application/vnd.github+json")?
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_json()
        .map_err(|e| e.to_string())?;
    Ok(release.offer(current, target))
}

fn download(offer: &Offer) -> Result<(), String> {
    let mut response = request(
        &format!("releases/assets/{}", offer.id),
        "application/octet-stream",
    )?;
    stage(
        &directory().map_err(|e| e.to_string())?,
        &offer.tag,
        offer.size,
        &offer.digest,
        response.body_mut().as_reader(),
    )
    .map(|_| ())
    .map_err(|e| e.to_string())
}

enum State {
    Idle,
    Available(Offer),
    Installed,
}

pub struct Updates {
    state: State,
    worker: Option<std::sync::mpsc::Receiver<Result<State, String>>>,
    next_check: Instant,
    error: Option<String>,
    deferred: bool,
    token_input: Option<String>,
}

impl Default for Updates {
    fn default() -> Self {
        Self {
            state: State::Idle,
            worker: None,
            next_check: Instant::now(),
            error: None,
            deferred: false,
            token_input: None,
        }
    }
}

impl Updates {
    fn run(
        &mut self,
        ctx: &egui::Context,
        work: impl FnOnce() -> Result<State, String> + Send + 'static,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        self.worker = Some(rx);
        self.error = None;
        std::thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    pub fn credential_dialog(&mut self, ctx: &egui::Context) -> bool {
        let Some(input) = self.token_input.as_mut() else {
            return false;
        };
        let mut close = false;
        egui::Modal::new(egui::Id::unique("update credentials")).show(ctx, |ui| {
            ui.heading("Connect private updates");
            ui.label("Use a fine-grained GitHub token with read-only Contents access to HundredBillion/lotus456.");
            ui.label("The token will be saved in your user configuration folder.");
            ui.add(egui::TextEdit::singleline(input).password(true).hint_text("GitHub token").char_limit(512));
            ui.horizontal(|ui| {
                if ui.button("Save and check").clicked() {
                    match token_path().and_then(|p| save_token(&p,input)) {
                        Ok(()) => { self.next_check = Instant::now(); self.error = None; close = true; }
                        Err(e) => self.error = Some(e.to_string()),
                    }
                }
                if ui.button("Cancel").clicked() {close = true;}
            });
            if let Some(error) = &self.error {ui.label(error);}
        });
        if close {
            self.token_input = None;
            ctx.request_repaint();
        }
        true
    }

    pub fn show(&mut self, ui: &mut egui::Ui, restart_allowed: bool) -> bool {
        let Some((current, target)) = channel() else {
            return false;
        };
        if let Some(rx) = &self.worker {
            use std::sync::mpsc::TryRecvError::*;
            match rx.try_recv() {
                Ok(Ok(state)) => self.state = state,
                Ok(Err(e)) => self.error = Some(e),
                Err(Disconnected) => self.error = Some("Update worker stopped".into()),
                Err(Empty) => {
                    if matches!(self.state, State::Available(_)) {
                        ui.label("Downloading update…");
                    }
                    return false;
                }
            }
            self.worker = None;
        }
        if !matches!(self.state, State::Installed) {
            let now = Instant::now();
            if now >= self.next_check {
                self.next_check = now + Duration::from_secs(6 * 3600);
                self.run(ui.ctx(), move || {
                    Ok(check(current, target)?.map_or(State::Idle, State::Available))
                });
                return false;
            }
            ui.ctx()
                .request_repaint_after(self.next_check.saturating_duration_since(now));
        }
        match &self.state {
            State::Idle => {}
            State::Available(offer) => {
                if ui
                    .button(format!("Update Available ({})", offer.tag))
                    .clicked()
                {
                    let offer = offer.clone();
                    self.run(ui.ctx(), move || {
                        download(&offer)?;
                        Ok(State::Installed)
                    });
                }
            }
            State::Installed if !self.deferred => {
                ui.label("Update ready");
                if ui
                    .add_enabled(restart_allowed, egui::Button::new("Save and restart"))
                    .clicked()
                {
                    return true;
                }
                if ui.button("Restart later").clicked() {
                    self.deferred = true;
                }
            }
            State::Installed => {}
        }
        if let Some(error) = &self.error {
            if ui
                .add_enabled(
                    restart_allowed,
                    egui::Button::new("Connect private updates…"),
                )
                .clicked()
            {
                self.token_input = Some(String::new());
            }
            if ui
                .small_button("Retry update")
                .on_hover_text(error)
                .clicked()
            {
                self.error = None;
                self.next_check = Instant::now();

                ui.ctx().request_repaint();
            }
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_complete_verified_download_becomes_launchable() {
        let dir = tempfile::tempdir().unwrap();
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        for bytes in [b"ab".as_slice(), b"abd", b"abcd"] {
            assert!(stage(dir.path(), "v2.0.0", 3, digest, bytes).is_err());
            assert!(latest_installed(dir.path(), "v1.0.0").is_none());
        }
        let installed = stage(dir.path(), "v2.0.0", 3, digest, b"abc".as_slice()).unwrap();
        assert_eq!(
            latest_installed(dir.path(), "v1.0.0"),
            Some(installed.clone())
        );
        assert!(latest_installed(dir.path(), "v2.0.0").is_none());
        assert_eq!(std::fs::read(installed).unwrap(), b"abc");
    }
    #[test]
    fn startup_ignores_unverified_or_damaged_installations() {
        let dir = tempfile::tempdir().unwrap();
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        fs::write(dir.path().join(format!("v9.0.0{EXT}")), b"unknown").unwrap();
        let good = stage(dir.path(), "v2.0.0", 3, digest, b"abc".as_slice()).unwrap();
        let damaged = stage(dir.path(), "v3.0.0", 3, digest, b"abc".as_slice()).unwrap();
        fs::write(damaged, b"bad").unwrap();
        assert_eq!(latest_installed(dir.path(), "v1.0.0"), Some(good));
    }
    #[test]
    fn offers_only_newer_stable_releases_for_this_build() {
        for (tag, expected) in [
            ("v1.10.0", true),
            ("v1.9.0", false),
            ("v1.8.0", false),
            ("v2.0.0-beta.1", false),
            ("main", false),
        ] {
            assert_eq!(is_newer("v1.9.0", tag), expected);
        }
    }

    #[test]
    fn requires_a_matching_release_asset_and_digest() {
        let target = "x86_64-pc-windows-msvc";
        let release = |draft, prerelease, digest, name: &str| Release {
            draft,
            prerelease,
            tag_name: "v2.0.0".into(),
            assets: vec![Asset {
                id: 77,
                size: 10,
                name: name.into(),
                digest,
            }],
        };
        let name = "lotus456-desktop-x86_64-pc-windows-msvc.exe";
        let digest = || Some(format!("sha256:{}", "a".repeat(64)));
        assert_eq!(
            release(false, false, digest(), name)
                .offer("v1.0.0", target)
                .unwrap()
                .id,
            77
        );
        for r in [
            release(true, false, digest(), name),
            release(false, true, digest(), name),
            release(false, false, None, name),
            release(false, false, digest(), "other"),
        ] {
            assert!(r.offer("v1.0.0", target).is_none());
        }
    }

    #[test]
    fn failed_child_startup_keeps_the_existing_session() {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.arg("--list");
        assert!(wait_for_window(&mut cmd, "v2.0.0").is_err());
    }
    #[test]
    fn configuring_private_updates_rejects_invalid_tokens_without_replacing_credentials() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config").join("github-token");
        save_token(&path, "github_pat_example").unwrap();
        for invalid in ["", "token\nheader", "two words"] {
            assert!(save_token(&path, invalid).is_err());
        }
        assert_eq!(fs::read_to_string(path).unwrap(), "github_pat_example");
    }
}
