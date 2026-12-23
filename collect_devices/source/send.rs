use std::collections::BTreeSet;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use coldplate_i18n::{tr, trf, trn};
use serde::{Deserialize, Serialize};

use crate::record::{Package, Time};
use demo::Demo;
pub(crate) use github::Taken;
use github::{Account, CLIENT, Github, Net, PROJECT, Project, Token, Web, encode};

mod demo;
mod github;
#[cfg(test)]
mod tests;

const MAIL: &str = "https://github.com/settings/emails";
const NOTE: &str = "package.json";
const UPLOAD: &str = "upload";
const AT_ONCE: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    Offline,
    Proxy,
    Certificate,
    Declined,
    Expired,
    Unverified,
    Narrow,
    SignedOut,
    Old,
    Account(String),
    Slow,
    Limited(u64),
    Down(u16),
    Taken(String),
    Path(String),
    TooMany(usize),
    NoFork,
    Answer(u16, String),
    Stopped,
}

impl Problem {
    pub fn text(&self) -> String {
        match self {
            Self::Offline => {
                tr("We couldn’t reach GitHub. Check the internet connection, then try again.")
            }
            Self::Proxy => tr(
                "The proxy of this network didn’t let us reach GitHub. Check the proxy settings or use another network, then try again.",
            ),
            Self::Certificate => tr(
                "The collector can’t trust the connection to GitHub. A virus scanner or a company network may be reading it. Pause the scanner’s check of secure connections, or upload the files in your browser.",
            ),
            Self::Declined => {
                tr("The sign-in was declined. Try again, or upload the files in your browser.")
            }
            Self::Expired => tr("The code has expired. Try again to get a new one."),
            Self::Unverified => tr(
                "GitHub hasn’t confirmed your email address yet. Confirm it in your GitHub settings, then try again.",
            ),
            Self::Narrow => tr(
                "GitHub didn’t give access to your public repositories. Try again and allow it, or upload the files in your browser.",
            ),
            Self::SignedOut => tr("GitHub ended the sign-in. Try again to sign in once more."),
            Self::Old => tr(
                "GitHub no longer accepts this version of the collector. Download the latest one, or upload the files in your browser.",
            ),
            // i18n: {0} is what GitHub answered, in English
            Self::Account(answer) => trf(
                "GitHub didn’t let this account copy the project. Accounts managed by a company often can’t. Use a personal account, or save the files and pass them on. GitHub’s answer: {0}",
                &[answer],
            ),
            Self::Slow => tr(
                "GitHub is still copying the project to your account. Try again in a few minutes.",
            ),
            Self::Limited(minutes) => trn(
                "GitHub accepts no more requests for now. Try again in {n} minute.",
                "GitHub accepts no more requests for now. Try again in {n} minutes.",
                usize::try_from(*minutes).unwrap_or(usize::MAX),
                &[],
            ),
            // i18n: {0} is an HTTP status number, such as 502
            Self::Down(status) => trf(
                "GitHub has a problem right now (status {0}). Try again later.",
                &[status],
            ),
            // i18n: {0} is the path of a file
            Self::Taken(path) => trf(
                "The project already has {0}, so these files can’t be sent. Run the collector again to make new ones.",
                &[path],
            ),
            // i18n: {0} is the path of a file
            Self::Path(path) => trf(
                "{0} doesn’t belong in the project. Go back and prepare the files again.",
                &[path],
            ),
            // i18n: {0} and {1} are numbers of files
            Self::TooMany(files) => trf(
                "GitHub’s page takes {0} files at a time, and there are {1}. Sign in with GitHub instead.",
                &[&AT_ONCE, files],
            ),
            Self::NoFork => tr(
                "We found no copy of the project under this name. Check the name, or create the copy first.",
            ),
            // i18n: {0} is an HTTP status number, {1} what GitHub answered, in English
            Self::Answer(status, answer) => trf(
                "GitHub answered with status {0}: {1}. Try again, or upload the files in your browser.",
                &[status, answer],
            ),
            Self::Stopped => tr("Stopped. No pull request was created."),
        }
    }

    pub fn again(&self) -> bool {
        !matches!(
            self,
            Self::Old | Self::Taken(_) | Self::Path(_) | Self::TooMany(_) | Self::Stopped
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Doing {
    Copy,
    Files { done: usize, of: usize },
    Request,
    Break(u64),
}

impl Doing {
    pub fn text(&self) -> String {
        match self {
            Self::Copy => {
                tr("GitHub is copying the project to your account. This can take a few minutes.")
            }
            // i18n: {0} of {1} files are uploaded
            Self::Files { done, of } => trf("Uploading files: {0} of {1}", &[done, of]),
            Self::Request => tr("Creating the pull request."),
            Self::Break(seconds) => trn(
                "GitHub asked us to wait {n} second.",
                "GitHub asked us to wait {n} seconds.",
                usize::try_from(*seconds).unwrap_or(usize::MAX),
                &[],
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Code {
        code: String,
        address: String,
        minutes: u64,
    },
    Check {
        account: String,
        destination: String,
        files: Vec<(String, usize)>,
    },
    Working(Doing),
    Done {
        address: String,
        earlier: bool,
    },
    Failed(Problem),
}

enum Order {
    Agree,
    Again,
    Stop,
}

struct Kit {
    net: Box<dyn Net + Send>,
    time: Box<dyn Time + Send>,
    pace: Duration,
}

struct Clock(Instant);

impl Time for Clock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }

    fn wait(&self, time: Duration) {
        thread::sleep(time);
    }
}

impl Kit {
    fn new(demo: bool) -> Self {
        Self {
            net: if demo {
                Box::new(Demo::default())
            } else {
                Box::new(Web::new())
            },
            time: Box::new(Clock(Instant::now())),
            pace: Duration::from_millis(if demo { 50 } else { 1000 }),
        }
    }

    fn github<'a>(&'a self, stop: &'a AtomicBool, tell: &'a dyn Fn(Doing)) -> Github<'a> {
        Github::new(&*self.net, &*self.time, self.pace, stop, tell)
    }
}

pub(crate) struct Sending {
    orders: Sender<Order>,
    stages: Receiver<Stage>,
    stop: Arc<AtomicBool>,
}

impl Drop for Sending {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Sending {
    pub fn start(package: &Package, folder: Option<&Path>, demo: bool) -> Self {
        Self::with(Kit::new(demo), package, folder)
    }

    fn with(kit: Kit, package: &Package, folder: Option<&Path>) -> Self {
        let (orders, received) = mpsc::channel();
        let (sender, stages) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            package: package.clone(),
            folder: folder.map(Into::into),
            orders: received,
            stages: sender,
            stop: stop.clone(),
        };
        let _ = thread::Builder::new()
            .name("send".into())
            .spawn(move || worker.run(&kit));
        Self {
            orders,
            stages,
            stop,
        }
    }

    pub fn poll(&self) -> Option<Stage> {
        self.stages.try_recv().ok()
    }

    pub fn wait(&self) -> Option<Stage> {
        self.stages.recv().ok()
    }

    pub fn agree(&self) {
        let _ = self.orders.send(Order::Agree);
    }

    pub fn again(&self) {
        let _ = self.orders.send(Order::Again);
    }

    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.orders.send(Order::Stop);
    }
}

struct Session {
    token: Token,
    account: Account,
    project: Project,
    agreed: bool,
}

struct Worker {
    package: Package,
    folder: Option<PathBuf>,
    orders: Receiver<Order>,
    stages: Sender<Stage>,
    stop: Arc<AtomicBool>,
}

impl Worker {
    fn show(&self, stage: Stage) {
        let _ = self.stages.send(stage);
    }

    fn by_hand(&self) -> Option<String> {
        read_note(self.folder.as_ref()?).ok()?.by_hand
    }

    fn run(&self, kit: &Kit) {
        let tell = |doing| self.show(Stage::Working(doing));
        let github = kit.github(&self.stop, &tell);
        let mut session = None;
        loop {
            match self.attempt(&github, &mut session) {
                Ok((address, earlier)) => {
                    if let Some(folder) = &self.folder {
                        let _ = remember(folder, &address);
                    }
                    self.show(Stage::Done { address, earlier });
                    return;
                }
                Err(Problem::Stopped) => return,
                Err(problem) => {
                    if matches!(problem, Problem::SignedOut | Problem::Account(_)) {
                        session = None;
                    }
                    let again = problem.again();
                    self.show(Stage::Failed(problem));
                    if !again {
                        return;
                    }
                }
            }
            loop {
                match self.orders.recv() {
                    Ok(Order::Again) => break,
                    Ok(Order::Agree) => {}
                    Ok(Order::Stop) | Err(_) => return,
                }
            }
        }
    }

    fn attempt(
        &self,
        github: &Github,
        session: &mut Option<Session>,
    ) -> Result<(String, bool), Problem> {
        let session = match session {
            Some(session) => session,
            none => {
                let code = github.code()?;
                self.show(Stage::Code {
                    code: code.user.clone(),
                    address: code.address.clone(),
                    minutes: code.minutes,
                });
                let token = github.token(&code)?;
                none.insert(Session {
                    account: github.account(&token)?,
                    project: github.project(Some(&token))?,
                    token,
                    agreed: false,
                })
            }
        };
        let Session {
            token,
            account,
            project,
            agreed,
        } = session;
        let head = format!("{}:{}", account.login, branch(&self.package));
        let mut earlier = github.request_of(project, token, &head)?;
        if earlier.is_none()
            && let Some(head) = self.by_hand()
        {
            earlier = github.request_with(project, Some(token), &head, &self.package)?;
        }
        if let Some(address) = earlier {
            return Ok((address, true));
        }
        let taken = github.taken(project, Some(token))?;
        let package = taken.renumber(&self.package);
        taken.check(&package)?;
        if !*agreed {
            while let Ok(order) = self.orders.try_recv() {
                if matches!(order, Order::Stop) {
                    return Err(Problem::Stopped);
                }
            }
            self.show(Stage::Check {
                account: account.login.clone(),
                destination: format!("https://github.com/{}", project.name),
                files: package
                    .files
                    .iter()
                    .map(|(path, content)| (path.clone(), content.len()))
                    .collect(),
            });
            while !*agreed {
                match self.orders.recv() {
                    Ok(Order::Agree) => *agreed = true,
                    Ok(Order::Again) => {}
                    Ok(Order::Stop) | Err(_) => return Err(Problem::Stopped),
                }
            }
        }
        github
            .send(project, token, account, &package)
            .map(|address| (address, false))
    }
}

pub(crate) fn rights() -> String {
    tr(
        "GitHub will ask you to give the collector write access to all your public repositories. There is no smaller choice for this kind of sign-in. The collector uses the access once and keeps no password or key. The files go through a public copy of the project that GitHub makes in your account.",
    )
}

pub(crate) fn access() -> String {
    format!("https://github.com/settings/connections/applications/{CLIENT}")
}

pub(crate) fn taken(demo: bool) -> Result<Taken, Problem> {
    taken_with(&Kit::new(demo))
}

fn taken_with(kit: &Kit) -> Result<Taken, Problem> {
    let stop = AtomicBool::new(false);
    let github = kit.github(&stop, &|_| {});
    github.taken(&github.project(None)?, None)
}

pub(crate) struct Page {
    pub text: String,
    pub address: String,
}

pub(crate) fn by_hand(package: &Package) -> Result<[Page; 2], Problem> {
    if package.files.len() > AT_ONCE {
        return Err(Problem::TooMany(package.files.len()));
    }
    Ok([
        Page {
            text: tr(
                "Sign in to GitHub and turn on “Keep my email addresses private”. Otherwise your email address can become public.",
            ),
            address: MAIL.into(),
        },
        Page {
            text: tr("Choose “Create fork”. This makes your own copy of the project."),
            address: format!("https://github.com/{PROJECT}/fork"),
        },
    ])
}

pub(crate) struct Fork {
    project: Project,
    own: Project,
    login: String,
}

pub(crate) fn find_fork(login: &str, saved: &mut Saved, demo: bool) -> Result<Fork, Problem> {
    find_fork_with(&Kit::new(demo), login, saved)
}

fn find_fork_with(kit: &Kit, login: &str, saved: &mut Saved) -> Result<Fork, Problem> {
    let login = login.trim().trim_end_matches('/');
    let login = login.rsplit('/').next().unwrap_or_default();
    let login = login.trim_start_matches('@');
    let letter = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
    if login.is_empty() || !login.bytes().all(letter) {
        return Err(Problem::NoFork);
    }
    let stop = AtomicBool::new(false);
    let github = kit.github(&stop, &|_| {});
    let look = || {
        let project = github.project(None)?;
        let own = github.fork_of(&project, login)?;
        Ok((github.taken(&project, None)?, project, own))
    };
    let (project, own) = match look() {
        Ok((taken, project, own)) => {
            saved.renumber(&taken)?;
            (project, own)
        }
        Err(Problem::NoFork) => return Err(Problem::NoFork),
        Err(_) => {
            let (owner, name) = PROJECT.split_once('/').unwrap_or_default();
            let expected = |owner| Project::expected(format!("{owner}/{name}"));
            (expected(owner), expected(login))
        }
    };
    let fork = Fork {
        project,
        own,
        login: login.into(),
    };
    let _ = change_note(&saved.folder, |note| note.by_hand = Some(fork.head()));
    Ok(fork)
}

impl Fork {
    fn head(&self) -> String {
        format!("{}:{}", self.login, self.own.branch)
    }

    pub fn pages(&self, package: &Package) -> [Page; 2] {
        let folders: BTreeSet<&str> = package
            .files
            .iter()
            .filter_map(|(path, _)| path.split('/').next())
            .collect();
        let folders = Vec::from_iter(folders);
        let mut request = format!(
            "https://github.com/{}/compare/{}...{}:{}?quick_pull=1&title={}",
            self.project.name,
            encode(&self.project.branch),
            self.login,
            encode(&self.own.branch),
            encode(&package.title)
        );
        let body = format!("&body={}", encode(&package.body));
        if request.len() + body.len() < 6000 {
            request.push_str(&body);
        }
        [
            Page {
                text: trn(
                    "Drag the folder {0} from the file manager onto this page. Wait until every file is listed, then choose “Commit changes”.",
                    "Drag the folders {0} from the file manager onto this page together. Wait until every file is listed, then choose “Commit changes”.",
                    folders.len(),
                    &[&folders.join(", ")],
                ),
                address: format!(
                    "https://github.com/{}/upload/{}",
                    self.own.name,
                    encode(&self.own.branch)
                ),
            },
            Page {
                text: tr("Check the files, then choose “Create pull request”."),
                address: request,
            },
        ]
    }

    pub fn sent(&self, package: &Package, demo: bool) -> Result<Option<String>, Problem> {
        self.sent_with(&Kit::new(demo), package)
    }

    fn sent_with(&self, kit: &Kit, package: &Package) -> Result<Option<String>, Problem> {
        let stop = AtomicBool::new(false);
        kit.github(&stop, &|_| {})
            .request_with(&self.project, None, &self.head(), package)
    }
}

#[derive(Serialize, Deserialize)]
struct Note {
    title: String,
    body: String,
    branch: String,
    changes: Vec<String>,
    files: Vec<String>,
    sent: Option<String>,
    by_hand: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Saved {
    pub folder: PathBuf,
    pub package: Package,
    pub sent: Option<String>,
}

pub(crate) fn branch(package: &Package) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for (path, content) in &package.files {
        let size = content.len().to_le_bytes();
        for byte in path.bytes().chain(size).chain(content.iter().copied()) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{}-{:08x}", package.branch, hash as u32)
}

pub(crate) fn packages() -> Option<PathBuf> {
    let state = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| Some(std::env::home_dir()?.join(".local/state")))
    };
    Some(state?.join("coldplate-collect").join("packages"))
}

fn create(folder: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.recursive(true).create(folder)
}

fn read_note(folder: &Path) -> io::Result<Note> {
    Ok(serde_json::from_slice(&fs::read(folder.join(NOTE))?)?)
}

fn write_note(folder: &Path, note: &Note) -> io::Result<()> {
    let new = folder.join("package.new");
    let mut file = fs::File::create(&new)?;
    file.write_all(&serde_json::to_vec_pretty(note)?)?;
    file.sync_all()?;
    fs::rename(new, folder.join(NOTE))
}

fn change_note(folder: &Path, change: impl FnOnce(&mut Note)) -> io::Result<()> {
    let mut note = read_note(folder)?;
    change(&mut note);
    write_note(folder, &note)
}

pub(crate) fn remember(folder: &Path, address: &str) -> io::Result<()> {
    change_note(folder, |note| note.sent = Some(address.into()))
}

impl Saved {
    pub fn save(packages: &Path, package: &Package) -> io::Result<Self> {
        let folder = packages.join(branch(package).replace('/', "-"));
        for (path, content) in &package.files {
            let file = folder.join(UPLOAD).join(path);
            if let Some(parent) = file.parent() {
                create(parent)?;
            }
            fs::write(file, content)?;
        }
        let (sent, by_hand) = read_note(&folder)
            .map(|note| (note.sent, note.by_hand))
            .unwrap_or_default();
        let note = Note {
            title: package.title.clone(),
            body: package.body.clone(),
            branch: package.branch.clone(),
            changes: package.changes.clone(),
            files: package.files.iter().map(|(path, _)| path.clone()).collect(),
            sent: sent.clone(),
            by_hand,
        };
        write_note(&folder, &note)?;
        Ok(Self {
            folder,
            package: package.clone(),
            sent,
        })
    }

    fn load(folder: PathBuf) -> io::Result<Self> {
        let note = read_note(&folder)?;
        let mut files = Vec::new();
        for path in note.files {
            let content = fs::read(folder.join(UPLOAD).join(&path))?;
            files.push((path, content));
        }
        Ok(Self {
            folder,
            package: Package {
                title: note.title,
                body: note.body,
                branch: note.branch,
                files,
                changes: note.changes,
            },
            sent: note.sent,
        })
    }

    pub fn waiting(packages: &Path) -> Vec<Self> {
        let Ok(folders) = fs::read_dir(packages) else {
            return vec![];
        };
        let mut found: Vec<_> = folders
            .filter_map(|entry| {
                let folder = entry.ok()?.path();
                let time = fs::metadata(folder.join(NOTE)).ok()?.modified().ok()?;
                let saved = Self::load(folder).ok()?;
                saved.sent.is_none().then_some((time, saved))
            })
            .collect();
        found.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
        found.into_iter().map(|(_, saved)| saved).collect()
    }

    fn renumber(&mut self, taken: &Taken) -> Result<(), Problem> {
        let Err(problem) = taken.check(&self.package) else {
            return Ok(());
        };
        let package = taken.renumber(&self.package);
        taken.check(&package)?;
        let packages = self.folder.parent().ok_or(problem.clone())?;
        let new = Self::save(packages, &package).map_err(|_| problem)?;
        let old = std::mem::replace(self, new);
        let _ = fs::remove_dir_all(old.folder);
        Ok(())
    }

    pub fn upload(&self) -> PathBuf {
        self.folder.join(UPLOAD)
    }
}

pub(crate) fn open(address: &str) -> bool {
    #[cfg(feature = "desktop")]
    return webbrowser::open(address).is_ok();
    #[cfg(not(feature = "desktop"))]
    {
        let _ = address;
        false
    }
}

pub(crate) fn show(folder: &Path) -> bool {
    let program = if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    std::process::Command::new(program)
        .arg(folder)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

fn line(input: &mut dyn BufRead, out: &mut dyn Write, question: &str) -> io::Result<String> {
    write!(out, "{question} ")?;
    out.flush()?;
    let mut line = String::new();
    input.read_line(&mut line)?;
    Ok(line.trim().to_owned())
}

fn ask(input: &mut dyn BufRead, out: &mut dyn Write, question: &str) -> io::Result<bool> {
    // i18n: The word a person types to agree in a terminal
    let yes = tr("yes");
    // i18n: {0} is a question, {1} the word for yes
    let question = trf("{0} Type {1} to agree:", &[&question, &yes]);
    let answer = line(input, out, &question)?.to_lowercase();
    Ok(answer == yes.to_lowercase() || answer == "yes" || answer == "y")
}

pub(crate) fn terminal(
    sending: &Sending,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    open: &dyn Fn(&str) -> bool,
) -> io::Result<Option<String>> {
    writeln!(out, "{}", rights())?;
    // i18n: {0} is a web address
    let remove = trf(
        "You can remove the collector’s access to your account here: {0}",
        &[&access()],
    );
    let mut signed_in = false;
    while let Some(stage) = sending.wait() {
        match stage {
            Stage::Code {
                code,
                address,
                minutes,
            } => {
                // i18n: {0} is a web address, {1} a number of minutes. The code follows below
                let text = trf(
                    "Open {0} and enter this code within {1} minutes:",
                    &[&address, &minutes],
                );
                writeln!(out, "\n{text}\n\n    {code}\n")?;
                open(&address);
            }
            Stage::Check {
                account,
                destination,
                files,
            } => {
                signed_in = true;
                for (path, size) in &files {
                    writeln!(out, "  {path} · {size} B")?;
                }
                // i18n: {0} is a GitHub account, {1} a web address
                let text = trf(
                    "Account: {0}. The files go to {1} in a public pull request.",
                    &[&account, &destination],
                );
                writeln!(out, "{text}")?;
                if !ask(input, out, &tr("Send them now?"))? {
                    writeln!(out, "{}\n{remove}", tr("Nothing was sent."))?;
                    return Ok(None);
                }
                sending.agree();
            }
            Stage::Working(doing) => writeln!(out, "{}", doing.text())?,
            Stage::Done { address, earlier } => {
                let text = if earlier {
                    tr("You already sent these files:")
                } else {
                    tr("Sent. Thank you. Your pull request:")
                };
                writeln!(out, "{text} {address}\n{remove}")?;
                return Ok(Some(address));
            }
            Stage::Failed(problem) => {
                writeln!(out, "{}", problem.text())?;
                if !problem.again() || !ask(input, out, &tr("Try again?"))? {
                    if signed_in {
                        writeln!(out, "{remove}")?;
                    }
                    return Ok(None);
                }
                sending.again();
            }
        }
        out.flush()?;
    }
    Ok(None)
}

pub(crate) fn terminal_by_hand(
    saved: &mut Saved,
    demo: bool,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    open: &dyn Fn(&str) -> bool,
) -> io::Result<Option<String>> {
    by_hand_with(&Kit::new(demo), saved, input, out, open)
}

fn by_hand_with(
    kit: &Kit,
    saved: &mut Saved,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
    open: &dyn Fn(&str) -> bool,
) -> io::Result<Option<String>> {
    let step = |page: &Page, input: &mut dyn BufRead, out: &mut dyn Write| {
        writeln!(out, "\n{}\n{}", page.text, page.address)?;
        open(&page.address);
        line(input, out, &tr("Press Enter when you are done.")).map(|_| ())
    };
    match by_hand(&saved.package) {
        Ok(pages) => {
            for page in &pages {
                step(page, input, out)?;
            }
        }
        Err(problem) => {
            writeln!(out, "{}", problem.text())?;
            return Ok(None);
        }
    }
    // i18n: {0} is the path of a folder
    let place = |saved: &Saved| trf("The files are in {0}.", &[&saved.upload().display()]);
    let fork = loop {
        let name = line(input, out, &tr("Your GitHub user name:"))?;
        if name.is_empty() {
            writeln!(out, "{}", place(saved))?;
            return Ok(None);
        }
        match find_fork_with(kit, &name, saved) {
            Ok(fork) => break fork,
            Err(problem) => {
                writeln!(out, "{}", problem.text())?;
                if !problem.again() {
                    return Ok(None);
                }
            }
        }
    };
    writeln!(out, "\n{}", place(saved))?;
    for page in &fork.pages(&saved.package) {
        step(page, input, out)?;
    }
    loop {
        match fork.sent_with(kit, &saved.package) {
            Ok(Some(address)) => {
                remember(&saved.folder, &address)?;
                let text = tr("Sent. Thank you. Your pull request:");
                writeln!(out, "{text} {address}")?;
                return Ok(Some(address));
            }
            Ok(None) => writeln!(out, "{}", tr("We found no pull request yet."))?,
            Err(problem) => writeln!(out, "{}", problem.text())?,
        }
        if !ask(input, out, &tr("Look again?"))? {
            return Ok(None);
        }
    }
}
