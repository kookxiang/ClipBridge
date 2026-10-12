use std::{env, path::PathBuf, process::Command};

use anyhow::{anyhow, Context, Result};

#[cfg(target_os = "macos")]
const LABEL: &str = "dev.kookxiang.clipbridge";
#[cfg(target_os = "windows")]
const WINDOWS_RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const WINDOWS_RUN_NAME: &str = "ClipBridge";
#[cfg(target_os = "macos")]
use std::{fs, path::Path};

/// Tray autostart only affects the next login; it must not start a second daemon now.
#[cfg(feature = "tray")]
pub fn tray_autostart_enabled() -> Result<bool> {
    #[cfg(target_os = "macos")]
    return Ok(tray_plist_path()?.exists());
    #[cfg(target_os = "windows")]
    return Ok(Command::new("reg")
        .args(["query", WINDOWS_RUN_KEY, "/v", "ClipBridgeTray"])
        .output()?
        .status
        .success());
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    Err(anyhow!(
        "tray autostart is not implemented on this platform"
    ))
}

#[cfg(feature = "tray")]
pub fn set_tray_autostart(enabled: bool) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let path = tray_plist_path()?;
        if enabled {
            let exe = current_exe()?;
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, render_tray_plist(&exe))?;
        } else if path.exists() {
            let output = Command::new("/usr/bin/trash")
                .arg(&path)
                .output()
                .context("failed to move tray startup entry to Trash")?;
            if !output.status.success() {
                return Err(anyhow!(
                    "failed to move tray startup entry to Trash: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                ));
            }
        }
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        let output = if enabled {
            let value = format!(r#""{}" tray"#, current_exe()?.display());
            Command::new("reg")
                .args([
                    "add",
                    WINDOWS_RUN_KEY,
                    "/v",
                    "ClipBridgeTray",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &value,
                    "/f",
                ])
                .output()?
        } else {
            Command::new("reg")
                .args(["delete", WINDOWS_RUN_KEY, "/v", "ClipBridgeTray", "/f"])
                .output()?
        };
        if !output.status.success() {
            return Err(anyhow!(
                "failed to update tray startup entry: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        return Ok(());
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    Err(anyhow!(
        "tray autostart is not implemented on this platform"
    ))
}

#[cfg(all(feature = "tray", target_os = "macos"))]
fn tray_plist_path() -> Result<PathBuf> {
    Ok(plist_path()?.with_file_name(format!("{LABEL}.tray.plist")))
}

#[cfg(all(feature = "tray", target_os = "macos"))]
fn render_tray_plist(exe: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{LABEL}.tray</string>
<key>ProgramArguments</key><array><string>{exe}</string><string>tray</string></array>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><false/>
</dict></plist>
"#,
        exe = xml_escape(&exe.display().to_string())
    )
}

pub fn install() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        return install_macos();
    }

    #[cfg(target_os = "windows")]
    {
        return install_windows();
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err(anyhow!(
            "service install is not implemented on this platform"
        ))
    }
}

pub fn uninstall() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        return uninstall_macos();
    }

    #[cfg(target_os = "windows")]
    {
        return uninstall_windows();
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err(anyhow!(
            "service uninstall is not implemented on this platform"
        ))
    }
}

pub fn status() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        return status_macos();
    }

    #[cfg(target_os = "windows")]
    {
        return status_windows();
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err(anyhow!(
            "service status is not implemented on this platform"
        ))
    }
}

fn current_exe() -> Result<PathBuf> {
    env::current_exe().context("failed to determine current executable path")
}

#[cfg(target_os = "macos")]
fn plist_path() -> Result<PathBuf> {
    let home = env::var("HOME").context("HOME is not set")?;
    Ok(Path::new(&home)
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{LABEL}.plist")))
}

#[cfg(target_os = "macos")]
fn launchctl_domain() -> Result<String> {
    let output = Command::new("id")
        .arg("-u")
        .output()
        .context("failed to query current uid")?;
    if !output.status.success() {
        return Err(anyhow!("id -u failed"));
    }
    let uid = String::from_utf8(output.stdout)?.trim().to_string();
    Ok(format!("gui/{uid}"))
}

#[cfg(target_os = "macos")]
fn install_macos() -> Result<()> {
    let exe = current_exe()?;
    let plist = plist_path()?;
    if let Some(parent) = plist.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&plist, render_plist(&exe))?;

    let domain = launchctl_domain()?;
    let _ = Command::new("launchctl")
        .args(["bootout", &domain])
        .arg(&plist)
        .output();

    let output = Command::new("launchctl")
        .args(["bootstrap", &domain])
        .arg(&plist)
        .output()
        .context("failed to run launchctl bootstrap")?;
    if !output.status.success() {
        return Err(anyhow!(
            "launchctl bootstrap failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    let output = Command::new("launchctl")
        .args(["enable", &format!("{domain}/{LABEL}")])
        .output()
        .context("failed to run launchctl enable")?;
    if !output.status.success() {
        return Err(anyhow!(
            "launchctl enable failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    println!("installed LaunchAgent at {}", plist.display());
    Ok(())
}

#[cfg(target_os = "macos")]
fn uninstall_macos() -> Result<()> {
    let plist = plist_path()?;
    let domain = launchctl_domain()?;

    let _ = Command::new("launchctl")
        .args(["bootout", &domain])
        .arg(&plist)
        .output();

    if plist.exists() {
        fs::remove_file(&plist)?;
        println!("removed LaunchAgent {}", plist.display());
    } else {
        println!("LaunchAgent not installed");
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn status_macos() -> Result<()> {
    let plist = plist_path()?;
    let domain = launchctl_domain()?;
    let output = Command::new("launchctl")
        .args(["print", &format!("{domain}/{LABEL}")])
        .output()
        .context("failed to run launchctl print")?;

    let loaded = output.status.success();
    let plist_exists = plist.exists();

    println!("platform = macos");
    println!("label = {}", LABEL);
    println!("plist = {}", plist.display());
    println!("installed = {}", plist_exists);
    println!("loaded = {}", loaded);
    Ok(())
}

#[cfg(target_os = "macos")]
fn render_plist(exe: &Path) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{label}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{exe}</string>
    <string>daemon</string>
    <string>run</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
</dict>
</plist>
"#,
        label = LABEL,
        exe = xml_escape(&exe.display().to_string()),
    )
}

#[cfg(target_os = "macos")]
fn xml_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(target_os = "windows")]
fn install_windows() -> Result<()> {
    let exe = current_exe()?;
    let value = format!(r#""{}" daemon run"#, exe.display());
    let output = Command::new("reg")
        .args([
            "add",
            WINDOWS_RUN_KEY,
            "/v",
            WINDOWS_RUN_NAME,
            "/t",
            "REG_SZ",
            "/d",
            &value,
            "/f",
        ])
        .output()
        .context("failed to write Run registry entry")?;
    if !output.status.success() {
        return Err(anyhow!(
            "reg add failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    println!("installed startup entry in {}", WINDOWS_RUN_KEY);
    Ok(())
}

#[cfg(target_os = "windows")]
fn uninstall_windows() -> Result<()> {
    let output = Command::new("reg")
        .args(["delete", WINDOWS_RUN_KEY, "/v", WINDOWS_RUN_NAME, "/f"])
        .output()
        .context("failed to delete Run registry entry")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("unable to find") || stderr.contains("Unable to find") {
            println!("startup entry not installed");
            return Ok(());
        }
        return Err(anyhow!("reg delete failed: {}", stderr.trim()));
    }
    println!("removed startup entry from {}", WINDOWS_RUN_KEY);
    Ok(())
}

#[cfg(target_os = "windows")]
fn status_windows() -> Result<()> {
    let output = Command::new("reg")
        .args(["query", WINDOWS_RUN_KEY, "/v", WINDOWS_RUN_NAME])
        .output()
        .context("failed to query Run registry entry")?;
    let installed = output.status.success();
    println!("platform = windows");
    println!("registry_key = {}", WINDOWS_RUN_KEY);
    println!("value_name = {}", WINDOWS_RUN_NAME);
    println!("installed = {}", installed);
    if installed {
        print!("{}", String::from_utf8_lossy(&output.stdout));
    }
    Ok(())
}
