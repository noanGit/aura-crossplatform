//! Small platform integration helpers shared across the app.

/// Open a URL or local path with the user's default external application.
pub fn open_external(target: &str) {
    let target = target.trim();
    if target.is_empty() {
        return;
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let is_url = target.starts_with("http://")
            || target.starts_with("https://")
            || target.starts_with("file://");
        let mut cmd = if is_url {
            let mut c = Command::new("rundll32.exe");
            c.args(["url.dll,FileProtocolHandler", target]);
            c
        } else {
            let mut c = Command::new("explorer.exe");
            c.arg(target);
            c
        };
        let _ = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    #[cfg(not(target_os = "windows"))]
    {
        use std::process::{Command, Stdio};
        let _ = Command::new("xdg-open")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}
