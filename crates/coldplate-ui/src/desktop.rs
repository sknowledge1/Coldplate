use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

pub const APP_ID: &str = "io.github.sknowledge1.Coldplate.Desktop";
const SCRIPT_NAME: &str = "coldplate-desktop-page";

fn script() -> String {
    format!(
        r#"function settle(window) {{
    if (window.resourceClass !== "{APP_ID}") {{
        return;
    }}
    window.noBorder = true;
    window.keepBelow = true;
    window.skipTaskbar = true;
    window.skipPager = true;
    window.skipSwitcher = true;
    window.onAllDesktops = true;
    window.frameGeometry = workspace.clientArea(KWin.FullScreenArea, window);
}}
workspace.windowList().forEach(settle);
workspace.windowAdded.connect(settle);
"#
    )
}

fn kwin(object: &str, method: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.kde.KWin",
            "--object-path",
            object,
            "--method",
            method,
        ])
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

pub fn let_clicks_through(window: &slint::Window) -> Option<bool> {
    use slint::winit_030::WinitWindowAccessor as _;
    window.with_winit_window(|window| window.set_cursor_hittest(false).is_ok())
}

fn unload() {
    let _ = kwin(
        "/Scripting",
        "org.kde.kwin.Scripting.unloadScript",
        &[SCRIPT_NAME],
    );
}

pub struct Behind {
    script: Option<PathBuf>,
}

impl Behind {
    pub fn arrange(folder: &Path) -> Self {
        let file = folder.join("desktop-page.js");
        let written =
            std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&file, script()));
        if written.is_err() {
            return Self { script: None };
        }
        unload();
        let loaded = kwin(
            "/Scripting",
            "org.kde.kwin.Scripting.loadScript",
            &[&file.to_string_lossy(), SCRIPT_NAME],
        )
        .is_some_and(|answer| !answer.contains("-1"));
        if loaded {
            let _ = kwin("/Scripting", "org.kde.kwin.Scripting.start", &[]);
        } else {
            eprintln!(
                "coldplate: this desktop takes no script that keeps the page behind other windows; \
                 it is shown as a window without a frame"
            );
        }
        Self {
            script: loaded.then_some(file),
        }
    }
}

impl Drop for Behind {
    fn drop(&mut self) {
        if let Some(file) = self.script.take() {
            unload();
            let _ = std::fs::remove_file(file);
        }
    }
}

#[derive(Default)]
pub struct OnDesktop {
    running: Option<(String, Child)>,
}

impl OnDesktop {
    pub fn page(&mut self) -> Option<&str> {
        if let Some((_, child)) = &mut self.running
            && !matches!(child.try_wait(), Ok(None))
        {
            self.running = None;
        }
        self.running.as_ref().map(|(page, _)| page.as_str())
    }

    pub fn clear(&mut self) {
        if let Some((_, mut child)) = self.running.take() {
            let _ = child.kill();
            let _ = child.wait();
            unload();
        }
    }

    pub fn show(&mut self, page: &str) -> std::io::Result<()> {
        self.clear();
        let child = Command::new(std::env::current_exe()?)
            .arg("--desktop")
            .arg(page)
            .stdin(Stdio::null())
            .spawn()?;
        self.running = Some((page.to_string(), child));
        Ok(())
    }
}

impl Drop for OnDesktop {
    fn drop(&mut self) {
        self.clear();
    }
}
