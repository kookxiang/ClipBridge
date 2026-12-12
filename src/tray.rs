use std::{process::Command, time::Duration};

use anyhow::Result;
use tao::{
    event::{Event, StartCause},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::run_return::EventLoopExtRunReturn,
};
use tokio::sync::{mpsc, oneshot, watch};
use tray_icon::{
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
    Icon, TrayIcon, TrayIconBuilder,
};

use crate::{
    config::AppConfig,
    daemon::{self, RescanReport, SyncControl},
    service,
    trust::{TrustEvent, TrustRequest},
};

#[derive(Debug)]
enum TrayEvent {
    Menu(MenuEvent),
    Peers(Vec<String>),
    Paused(bool),
    Rescanned(Result<RescanReport, String>),
    Autostart(Result<bool, String>),
    Error(String),
    Stopped(String),
    Quit,
    TrustRequested(TrustRequest),
}

struct TrayUi {
    _icon: TrayIcon,
    status: MenuItem,
    peers: Submenu,
    pause: CheckMenuItem,
    rescan: MenuItem,
    autostart: CheckMenuItem,
    logs: MenuItem,
    error: Submenu,
    quit: MenuItem,
    paused: bool,
    pause_pending: bool,
    rescan_pending: bool,
    mdns_enabled: bool,
    stopped: bool,
    peer_labels: Vec<String>,
}

impl TrayUi {
    fn new(config: &AppConfig) -> Result<Self> {
        let menu = Menu::new();
        let status = MenuItem::new("状态：启动中…", false, None);
        let device = MenuItem::new(format!("设备：{}", config.device_name), false, None);
        let encryption = MenuItem::new("加密：已启用", false, None);
        let peers = Submenu::new("已连接设备（0）", true);
        peers.append(&MenuItem::new("暂无连接", false, None))?;
        let pause = CheckMenuItem::new("暂停同步", false, false, None);
        let rescan = MenuItem::new(
            if config.mdns_enabled {
                "重新扫描并连接"
            } else {
                "重新扫描并连接（mDNS 已关闭）"
            },
            false,
            None,
        );
        let supported = cfg!(any(target_os = "macos", target_os = "windows"));
        let autostart = CheckMenuItem::new(
            if supported {
                "登录时启动"
            } else {
                "登录时启动（暂不支持）"
            },
            false,
            false,
            None,
        );
        let logs = MenuItem::new("打开日志目录", true, None);
        let error = Submenu::new("错误详情", false);
        let quit = MenuItem::new("退出 ClipBridge", true, None);
        menu.append_items(&[
            &status,
            &device,
            &encryption,
            &peers,
            &rescan,
            &PredefinedMenuItem::separator(),
            &pause,
            &autostart,
            &logs,
            &error,
            &PredefinedMenuItem::separator(),
            &quit,
        ])?;
        let builder = TrayIconBuilder::new().with_tooltip("ClipBridge — 局域网剪贴板同步");
        #[cfg(target_os = "macos")]
        let builder = builder.with_icon_templated(clipboard_icon()?);
        #[cfg(not(target_os = "macos"))]
        let builder = builder.with_icon(clipboard_icon()?);
        let icon = builder
            .with_menu_on_left_click(true)
            .with_menu(Box::new(menu))
            .build()?;
        Ok(Self {
            _icon: icon,
            status,
            peers,
            pause,
            rescan,
            autostart,
            logs,
            error,
            quit,
            paused: false,
            pause_pending: false,
            rescan_pending: false,
            mdns_enabled: config.mdns_enabled,
            stopped: false,
            peer_labels: Vec::new(),
        })
    }

    fn show_error(&self, message: &str) -> Result<()> {
        tracing::error!("tray action failed: {message}");
        while self.error.remove_at(0).is_some() {}
        // Keep details out of the main menu and fit long OS errors in a submenu.
        let chars: Vec<_> = message.chars().collect();
        for line in chars.chunks(64) {
            self.error
                .append(&MenuItem::new(line.iter().collect::<String>(), false, None))?;
        }
        self.error.set_enabled(true);
        Ok(())
    }

    fn update_peers(&mut self, labels: Vec<String>) -> Result<()> {
        if self.stopped {
            return Ok(());
        }
        self.status.set_text(if self.paused {
            "状态：已暂停"
        } else {
            "状态：同步中"
        });
        self.pause.set_enabled(!self.pause_pending);
        self.rescan
            .set_enabled(self.mdns_enabled && !self.rescan_pending);
        if labels == self.peer_labels {
            return Ok(());
        }
        while self.peers.remove_at(0).is_some() {}
        self.peers
            .set_text(format!("已连接设备（{}）", labels.len()));
        if labels.is_empty() {
            self.peers.append(&MenuItem::new("暂无连接", false, None))?;
        } else {
            for label in &labels {
                self.peers.append(&MenuItem::new(label, false, None))?;
            }
        }
        self.peer_labels = labels;
        Ok(())
    }
}

pub fn run() -> Result<()> {
    let config = AppConfig::load_or_create()?;
    let runtime = tokio::runtime::Runtime::new()?;
    let mut event_loop = EventLoopBuilder::<TrayEvent>::with_user_event().build();
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
        event_loop.set_dock_visibility(false);
        event_loop.set_activate_ignoring_other_apps(false);
    }
    let proxy = event_loop.create_proxy();
    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(move |event| {
        let _ = menu_proxy.send_event(TrayEvent::Menu(event));
    }));
    let control = SyncControl::for_tray();
    let (status_tx, status_rx) = watch::channel(Vec::new());
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (rescan_tx, rescan_rx) = mpsc::channel(1);
    let mut rescan_rx = Some(rescan_rx);
    let mut daemon_task = None;
    let mut ui = None;
    let mut startup_error = None;
    let (trust_tx, mut trust_rx) = mpsc::channel(16);
    let trust_proxy = proxy.clone();
    runtime.spawn(async move {
        while let Some(event) = trust_rx.recv().await {
            let event = match event {
                TrustEvent::Request(request) => TrayEvent::TrustRequested(request),
                TrustEvent::Error(message) => TrayEvent::Error(message),
            };
            if trust_proxy.send_event(event).is_err() {
                break;
            }
        }
    });

    event_loop.run_return(|event, _, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::NewEvents(StartCause::Init) => {
                // AppKit needs a running main-thread event loop before creating the icon.
                match TrayUi::new(&config) {
                    Ok(new_ui) => ui = Some(new_ui),
                    Err(err) => {
                        startup_error = Some(err);
                        *flow = ControlFlow::Exit;
                        return;
                    }
                }
                let daemon_proxy = proxy.clone();
                let daemon_config = config.clone();
                let daemon_control = control.clone();
                let sender = status_tx.clone();
                let mut shutdown = shutdown_rx.clone();
                let rescans = rescan_rx.take().unwrap();
                let trust_events = trust_tx.clone();
                daemon_task = Some(runtime.spawn(async move {
                    tokio::select! {
                        result = daemon::run_with_control(daemon_config, daemon_control.clone(), sender, rescans, trust_events) => {
                            daemon_control.set_paused(true).await;
                            let message = match result {
                                Err(err) => format!("{err:#}。若已有 daemon 运行，请先停止它再启动托盘。"),
                                Ok(()) => "同步服务已停止".to_string(),
                            };
                            let _ = daemon_proxy.send_event(TrayEvent::Stopped(message));
                        }
                        _ = shutdown.changed() => {}
                    }
                }));
                let status_proxy = proxy.clone();
                let mut status_rx = status_rx.clone();
                runtime.spawn(async move {
                    while status_rx.changed().await.is_ok() {
                        let peers = status_rx.borrow_and_update().clone();
                        if status_proxy.send_event(TrayEvent::Peers(peers)).is_err() {
                            break;
                        }
                    }
                });
                let signal_proxy = proxy.clone();
                runtime.spawn(async move {
                    if tokio::signal::ctrl_c().await.is_ok() {
                        let _ = signal_proxy.send_event(TrayEvent::Quit);
                    }
                });
                if cfg!(any(target_os = "macos", target_os = "windows")) {
                    let startup_proxy = proxy.clone();
                    runtime.spawn_blocking(move || {
                        let result = service::tray_autostart_enabled().map_err(|err| format!("{err:#}"));
                        let _ = startup_proxy.send_event(TrayEvent::Autostart(result));
                    });
                }
            }
            Event::UserEvent(TrayEvent::Quit) => *flow = ControlFlow::Exit,
            Event::UserEvent(event) => {
                let Some(ui) = ui.as_mut() else { return; };
                let result = match event {
                    TrayEvent::TrustRequested(request) => {
                        if ui.stopped || request.response.is_closed() { return; }
                        let allowed = crate::dialog::confirm_trust(&request);
                        let _ = request.response.send(allowed);
                        Ok(())
                    }
                    TrayEvent::Menu(event) if event.id == *ui.quit.id() => {
                        *flow = ControlFlow::Exit;
                        Ok(())
                    }
                    TrayEvent::Menu(event) if event.id == *ui.pause.id() => {
                        let paused = !ui.paused;
                        ui.pause_pending = true;
                        ui.pause.set_checked(ui.paused);
                        ui.pause.set_enabled(false);
                        let control = control.clone();
                        let proxy = proxy.clone();
                        runtime.spawn(async move {
                            control.set_paused(paused).await;
                            let _ = proxy.send_event(TrayEvent::Paused(paused));
                        });
                        Ok(())
                    }
                    TrayEvent::Menu(event) if event.id == *ui.rescan.id() => {
                        if ui.stopped || ui.rescan_pending || !ui.mdns_enabled { return; }
                        ui.rescan_pending = true;
                        ui.rescan.set_text("正在扫描并连接…");
                        ui.rescan.set_enabled(false);
                        let sender = rescan_tx.clone();
                        let proxy = proxy.clone();
                        runtime.spawn(async move {
                            let (response, result) = oneshot::channel();
                            let outcome = async {
                                sender.send(response).await
                                    .map_err(|_| "同步服务已停止".to_string())?;
                                result.await
                                    .map_err(|_| "扫描任务已停止".to_string())?
                                    .map_err(|err| format!("{err:#}"))
                            }.await;
                            let _ = proxy.send_event(TrayEvent::Rescanned(outcome));
                        });
                        Ok(())
                    }
                    TrayEvent::Menu(event) if event.id == *ui.autostart.id() => {
                        let enabled = ui.autostart.is_checked();
                        ui.autostart.set_checked(!enabled);
                        ui.autostart.set_enabled(false);
                        let proxy = proxy.clone();
                        runtime.spawn_blocking(move || {
                            let result = service::set_tray_autostart(enabled)
                                .and_then(|_| service::tray_autostart_enabled())
                                .map_err(|err| format!("{err:#}"));
                            let _ = proxy.send_event(TrayEvent::Autostart(result));
                        });
                        Ok(())
                    }
                    TrayEvent::Menu(event) if event.id == *ui.logs.id() => {
                        let proxy = proxy.clone();
                        runtime.spawn_blocking(move || {
                            if let Err(err) = open_logs() {
                                let _ = proxy.send_event(TrayEvent::Error(format!("{err:#}")));
                            }
                        });
                        Ok(())
                    }
                    TrayEvent::Peers(labels) => ui.update_peers(labels),
                    TrayEvent::Paused(paused) => {
                        if ui.stopped { return; }
                        ui.paused = paused;
                        ui.pause_pending = false;
                        ui.pause.set_checked(paused);
                        ui.pause.set_enabled(true);
                        ui.status.set_text(if paused { "状态：已暂停" } else { "状态：同步中" });
                        Ok(())
                    }
                    TrayEvent::Rescanned(result) => {
                        if ui.stopped { return; }
                        ui.rescan_pending = false;
                        ui.rescan.set_enabled(ui.mdns_enabled);
                        match result {
                            Ok(report) => {
                                ui.rescan.set_text(rescan_label(&report));
                                if report.failures.is_empty() {
                                    Ok(())
                                } else {
                                    ui.show_error(&format!("扫描连接失败：{}", report.failures.join("；")))
                                }
                            }
                            Err(err) => {
                                ui.rescan.set_text("重新扫描并连接（扫描失败）");
                                ui.show_error(&err)
                            }
                        }
                    }
                    TrayEvent::Autostart(result) => {
                        ui.autostart.set_enabled(true);
                        match result {
                            Ok(enabled) => { ui.autostart.set_checked(enabled); Ok(()) }
                            Err(err) => ui.show_error(&err),
                        }
                    }
                    TrayEvent::Stopped(message) => {
                        ui.stopped = true;
                        ui.status.set_text("状态：同步服务未运行");
                        ui.pause.set_enabled(false);
                        ui.rescan.set_enabled(false);
                        ui.show_error(&message)
                    }
                    TrayEvent::Error(message) => ui.show_error(&message),
                    _ => Ok(()),
                };
                if let Err(err) = result {
                    tracing::error!("failed to update tray menu: {err:#}");
                }
            }
            _ => {}
        }
    });

    MenuEvent::set_event_handler(None::<fn(MenuEvent)>);
    shutdown_tx.send_replace(true);
    // Drop the daemon future and its mDNS registration before stopping workers.
    if let Some(task) = daemon_task {
        runtime.block_on(async {
            let _ = tokio::time::timeout(Duration::from_secs(1), task).await;
        });
    }
    drop(ui);
    runtime.shutdown_timeout(Duration::from_secs(1));
    if let Some(err) = startup_error {
        return Err(err);
    }
    Ok(())
}

fn rescan_label(report: &RescanReport) -> String {
    if report.discovered == 0 {
        "重新扫描并连接（未发现设备）".to_string()
    } else if !report.failures.is_empty() {
        format!("重新扫描并连接（{} 台失败）", report.failures.len())
    } else if report.connecting == 0 {
        format!("重新扫描并连接（发现 {} 台，无需重连）", report.discovered)
    } else {
        format!("重新扫描并连接（发起 {} 台连接）", report.connecting)
    }
}

fn open_logs() -> Result<()> {
    let path = crate::config::log_dir()?;
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer.exe"
    } else {
        "xdg-open"
    };
    let status = Command::new(opener).arg(path).status()?;
    anyhow::ensure!(status.success(), "无法打开日志目录：{status}");
    Ok(())
}

fn clipboard_icon() -> Result<Icon> {
    let mut rgba = vec![0; 32 * 32 * 4];
    for y in 0..32 {
        for x in 0..32 {
            let outline = (6..26).contains(&x)
                && (6..30).contains(&y)
                && (!(8..24).contains(&x) || !(8..28).contains(&y));
            let clip = (11..21).contains(&x)
                && (2..9).contains(&y)
                && (!(13..19).contains(&x) || !(4..7).contains(&y));
            let line = (11..21).contains(&x) && [13, 14, 19, 20, 25].contains(&y);
            if outline || clip || line {
                rgba[(y * 32 + x) * 4..(y * 32 + x) * 4 + 4].copy_from_slice(&[64, 128, 224, 255]);
            }
        }
    }
    Ok(Icon::from_rgba(rgba, 32, 32)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rescan_results_distinguish_empty_existing_and_started_connections() {
        assert_eq!(
            rescan_label(&RescanReport::default()),
            "重新扫描并连接（未发现设备）"
        );
        assert_eq!(
            rescan_label(&RescanReport {
                discovered: 2,
                ..RescanReport::default()
            }),
            "重新扫描并连接（发现 2 台，无需重连）"
        );
        assert_eq!(
            rescan_label(&RescanReport {
                discovered: 2,
                connecting: 1,
                failures: vec![]
            }),
            "重新扫描并连接（发起 1 台连接）"
        );
    }

    #[test]
    fn rescan_partial_failure_is_visible_even_when_another_connection_started() {
        assert_eq!(
            rescan_label(&RescanReport {
                discovered: 2,
                connecting: 1,
                failures: vec!["unreachable device".into()],
            }),
            "重新扫描并连接（1 台失败）"
        );
    }
}
