#![windows_subsystem = "windows"]

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
use flate2::read::ZlibDecoder;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

const PAYLOAD_ZLIB: &[u8] = include_bytes!("../assets/storium.zlib");
const CREATE_NO_WINDOW: u32 = 0x08000000;
const APP_VERSION: &str = "0.3.0";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Ready,
    Working,
    Done,
    Failed,
}

enum ProgressMsg {
    Step(f32, String),
    Finished(Result<(), String>),
}

struct SetupApp {
    uninstall_mode: bool,
    dark_mode: bool,
    lang_id: bool, // true = Indonesia (Gaul), false = English
    install_dir: PathBuf,
    desktop_shortcut: bool,
    start_menu_shortcut: bool,
    launch_after: bool,
    stage: Stage,
    progress: f32,
    status_text: String,
    error_text: Option<String>,
    rx: Option<Receiver<ProgressMsg>>,
    screenshot_out: Option<PathBuf>,
    screenshot_frames: u32,
    screenshot_requested: bool,
}

impl SetupApp {
    fn new(uninstall_mode: bool, screenshot_out: Option<PathBuf>, ctx: &egui::Context) -> Self {
        load_windows_fonts(ctx);
        let default_dir = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("C:\\Users\\Public"))
            .join("Programs")
            .join("Storium");
        Self {
            uninstall_mode,
            dark_mode: false,
            lang_id: true,
            install_dir: default_dir,
            desktop_shortcut: true,
            start_menu_shortcut: true,
            launch_after: true,
            stage: Stage::Ready,
            progress: 0.0,
            status_text: String::new(),
            error_text: None,
            rx: None,
            screenshot_out,
            screenshot_frames: 0,
            screenshot_requested: false,
        }
    }

    fn t<'a>(&self, en: &'a str, id: &'a str) -> &'a str {
        if self.lang_id { id } else { en }
    }

    fn start_install(&mut self) {
        self.stage = Stage::Working;
        self.progress = 0.08;
        self.status_text = self
            .t("Preparing installation...", "Nyiapin instalasi...")
            .to_string();
        let dir = self.install_dir.clone();
        let desktop = self.desktop_shortcut;
        let start_menu = self.start_menu_shortcut;
        let lang_id = self.lang_id;
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);

        std::thread::spawn(move || {
            let tr_s = |en: &str, id: &str| if lang_id { id.to_string() } else { en.to_string() };
            let _ = tx.send(ProgressMsg::Step(0.25, tr_s("Extracting Storium...", "Ngekstrak Storium...")));
            let res = (|| -> Result<(), String> {
                std::fs::create_dir_all(&dir)
                    .map_err(|e| format!("Failed to create folder: {}", e))?;

                let mut decoder = ZlibDecoder::new(PAYLOAD_ZLIB);
                let mut exe_bytes = Vec::with_capacity(6 * 1024 * 1024);
                decoder
                    .read_to_end(&mut exe_bytes)
                    .map_err(|e| format!("Decompress failed: {}", e))?;
                let exe_path = dir.join("storium.exe");
                std::fs::write(&exe_path, &exe_bytes)
                    .map_err(|e| format!("Write storium.exe failed: {}", e))?;

                let _ = tx.send(ProgressMsg::Step(0.58, tr_s("Creating shortcuts...", "Bikin shortcut...")));
                if let Ok(self_exe) = std::env::current_exe() {
                    let uninst = dir.join("uninstall.exe");
                    if self_exe != uninst {
                        let _ = std::fs::copy(&self_exe, &uninst);
                    }
                }

                if desktop {
                    if let Some(desk) = desktop_dir() {
                        let _ = create_shortcut(&desk.join("Storium.lnk"), &exe_path, &dir);
                    }
                }
                if start_menu {
                    if let Some(sm) = start_menu_programs_dir() {
                        let folder = sm.join("Storium");
                        let _ = std::fs::create_dir_all(&folder);
                        let _ = create_shortcut(&folder.join("Storium.lnk"), &exe_path, &dir);
                    }
                }

                let _ = tx.send(ProgressMsg::Step(0.85, tr_s("Registering in Windows...", "Daftarin ke Windows...")));
                let uninst_exe = dir.join("uninstall.exe");
                let kb_size = (exe_bytes.len() / 1024).max(1) as u32;
                register_uninstaller(&dir, &exe_path, &uninst_exe, kb_size)?;
                Ok(())
            })();

            let _ = tx.send(ProgressMsg::Finished(res));
        });
    }

    fn start_uninstall(&mut self) {
        self.stage = Stage::Working;
        self.progress = 0.2;
        self.status_text = self.t("Removing Storium...", "Ngehapus Storium...").to_string();
        let dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| self.install_dir.clone());
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);

        std::thread::spawn(move || {
            let res = (|| -> Result<(), String> {
                let exe_path = dir.join("storium.exe");
                if exe_path.exists() {
                    let _ = std::fs::remove_file(&exe_path);
                }
                if let Some(desk) = desktop_dir() {
                    let _ = std::fs::remove_file(desk.join("Storium.lnk"));
                }
                if let Some(sm) = start_menu_programs_dir() {
                    let folder = sm.join("Storium");
                    let _ = std::fs::remove_dir_all(folder);
                }
                let _ = std::process::Command::new("reg.exe")
                    .args([
                        "delete",
                        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Storium",
                        "/f",
                    ])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
                Ok(())
            })();
            let _ = tx.send(ProgressMsg::Finished(res));
        });
    }

    fn poll_worker(&mut self) {
        let Some(rx) = self.rx.take() else { return };
        let mut keep = true;
        while let Ok(msg) = rx.try_recv() {
            match msg {
                ProgressMsg::Step(p, txt) => {
                    self.progress = p;
                    self.status_text = txt;
                }
                ProgressMsg::Finished(res) => {
                    keep = false;
                    match res {
                        Ok(()) => {
                            self.progress = 1.0;
                            self.stage = Stage::Done;
                        }
                        Err(e) => {
                            self.error_text = Some(e);
                            self.stage = Stage::Failed;
                        }
                    }
                }
            }
        }
        if keep {
            self.rx = Some(rx);
        }
    }
}

impl eframe::App for SetupApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        Color32::TRANSPARENT.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_worker();
        if self.stage == Stage::Working {
            ctx.request_repaint();
        }

        if let Some(out_path) = self.screenshot_out.clone() {
            let captured = ctx.input(|i| {
                i.events.iter().find_map(|ev| {
                    if let egui::Event::Screenshot { image, .. } = ev {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            });
            if let Some(img) = captured {
                save_rgba_png(&out_path, img.width(), img.height(), img.as_raw());
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                self.screenshot_frames += 1;
                if self.screenshot_frames >= 6 && !self.screenshot_requested {
                    self.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
                }
                ctx.request_repaint();
            }
        }

        let dark = self.dark_mode;
        let bg = if dark { Color32::from_rgb(20, 25, 29) } else { Color32::from_rgb(245, 248, 247) };
        let card = if dark { Color32::from_rgb(28, 35, 40) } else { Color32::WHITE };
        let subtle = if dark { Color32::from_rgb(38, 47, 53) } else { Color32::from_rgb(236, 241, 240) };
        let mint = if dark { Color32::from_rgb(30, 62, 57) } else { Color32::from_rgb(225, 242, 237) };
        let teal = Color32::from_rgb(45, 149, 135);
        let teal_dark = if dark { Color32::from_rgb(122, 212, 198) } else { Color32::from_rgb(31, 122, 110) };
        let text_main = if dark { Color32::from_rgb(235, 240, 242) } else { Color32::from_rgb(34, 42, 48) };
        let text_muted = if dark { Color32::from_rgb(148, 160, 168) } else { Color32::from_rgb(112, 124, 132) };
        let text_warm = if dark { Color32::from_rgb(230, 130, 108) } else { Color32::from_rgb(198, 92, 68) };

        let mut visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        visuals.panel_fill = Color32::TRANSPARENT;
        visuals.widgets.inactive.bg_fill = subtle;
        visuals.widgets.hovered.bg_fill = mint;
        ctx.set_visuals(visuals);

        let screen = ctx.screen_rect();
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(bg).inner_margin(Margin::ZERO))
            .show(ctx, |ui| {
                let inner_rect = screen;
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
                    ui.set_clip_rect(inner_rect);

                    // Top bar (50px)
                    let (hdr_rect, hdr_resp) = ui.allocate_exact_size(Vec2::new(inner_rect.width(), 50.0), egui::Sense::click_and_drag());
                    if hdr_resp.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    ui.painter().rect_filled(hdr_rect, CornerRadius::ZERO, card);
                    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(hdr_rect.shrink2(Vec2::new(18.0, 8.0))), |ui| {
                        ui.horizontal_centered(|ui| {
                            // macOS traffic lights
                            let (c_rect, c_resp) = ui.allocate_exact_size(Vec2::splat(13.0), egui::Sense::click());
                            ui.painter().circle_filled(c_rect.center(), 6.0, Color32::from_rgb(255, 95, 87));
                            if c_resp.clicked() && self.stage != Stage::Working {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            ui.add_space(6.0);
                            let (m_rect, m_resp) = ui.allocate_exact_size(Vec2::splat(13.0), egui::Sense::click());
                            ui.painter().circle_filled(m_rect.center(), 6.0, Color32::from_rgb(254, 188, 46));
                            if m_resp.clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                            }
                            ui.add_space(12.0);
                            draw_logo(ui, 18.0, teal);
                            ui.label(RichText::new("Storium Setup").size(15.5).strong().color(text_main));

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(if self.dark_mode { "Light" } else { "Dark" })
                                                .size(11.5)
                                                .color(text_muted),
                                        )
                                        .fill(subtle)
                                        .corner_radius(CornerRadius::same(7)),
                                    )
                                    .clicked()
                                {
                                    self.dark_mode = !self.dark_mode;
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(if self.lang_id { "ID Gaul" } else { "English" })
                                                .size(11.5)
                                                .color(teal_dark),
                                        )
                                        .fill(mint)
                                        .corner_radius(CornerRadius::same(7)),
                                    )
                                    .clicked()
                                {
                                    self.lang_id = !self.lang_id;
                                }
                            });
                        });
                    });

                    // Body
                    ui.add_space(16.0);
                    egui::Frame::new().inner_margin(Margin::symmetric(28, 8)).show(ui, |ui| {
                        match (self.uninstall_mode, self.stage) {
                            (false, Stage::Ready) => {
                                ui.label(
                                    RichText::new(self.t(
                                        &format!("Install Storium v{}", APP_VERSION),
                                        &format!("Pasang Storium v{}", APP_VERSION),
                                    ))
                                    .size(22.0)
                                    .strong()
                                    .color(text_main),
                                );
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(self.t(
                                        "Fast native Windows disk usage analyzer & smart cleaner.",
                                        "Aplikasi analisis pemakaian disk Windows yang ngebut & bersih-bersih aman.",
                                    ))
                                    .size(13.0)
                                    .color(text_muted),
                                );
                                ui.add_space(18.0);

                                // Install folder card
                                egui::Frame::new()
                                    .fill(card)
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::same(14))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(self.t("Install location", "Folder instalasi"))
                                                .size(11.5)
                                                .color(text_muted),
                                        );
                                        ui.add_space(6.0);
                                        ui.horizontal(|ui| {
                                            let path_s = self.install_dir.to_string_lossy().to_string();
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(path_s).size(12.5).color(text_main),
                                                )
                                                .truncate(),
                                            );
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if ui
                                                    .add(
                                                        egui::Button::new(
                                                            RichText::new(self.t("Browse...", "Ganti..."))
                                                                .size(12.0)
                                                                .color(teal_dark),
                                                        )
                                                        .fill(mint)
                                                        .corner_radius(CornerRadius::same(7)),
                                                    )
                                                    .clicked()
                                                {
                                                    if let Some(p) = rfd::FileDialog::new().pick_folder() {
                                                        self.install_dir = p.join("Storium");
                                                    }
                                                }
                                            });
                                        });
                                    });

                                ui.add_space(14.0);
                                let desk_lbl = self.t("Create Desktop shortcut", "Bikin shortcut di Desktop").to_string();
                                let sm_lbl = self.t("Create Start Menu shortcut", "Bikin shortcut di Start Menu").to_string();
                                ui.checkbox(
                                    &mut self.desktop_shortcut,
                                    RichText::new(desk_lbl).color(text_main),
                                );
                                ui.checkbox(
                                    &mut self.start_menu_shortcut,
                                    RichText::new(sm_lbl).color(text_main),
                                );

                                ui.add_space(24.0);
                                ui.horizontal(|ui| {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(self.t("Install Now", "Pasang Sekarang"))
                                                        .size(13.5)
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(teal)
                                                .min_size(Vec2::new(146.0, 36.0))
                                                .corner_radius(CornerRadius::same(9)),
                                            )
                                            .clicked()
                                        {
                                            self.start_install();
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(self.t("Cancel", "Batal"))
                                                        .size(13.0)
                                                        .color(text_main),
                                                )
                                                .fill(subtle)
                                                .min_size(Vec2::new(84.0, 36.0))
                                                .corner_radius(CornerRadius::same(9)),
                                            )
                                            .clicked()
                                        {
                                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                        }
                                    });
                                });
                            }
                            (true, Stage::Ready) => {
                                ui.label(
                                    RichText::new(self.t("Uninstall Storium", "Hapus Storium"))
                                        .size(22.0)
                                        .strong()
                                        .color(text_main),
                                );
                                ui.add_space(8.0);
                                ui.label(
                                    RichText::new(self.t(
                                        "This will remove Storium and its shortcuts from your PC.",
                                        "Ini bakal ngehapus Storium beserta shortcut-nya dari PC kamu.",
                                    ))
                                    .size(13.0)
                                    .color(text_muted),
                                );
                                ui.add_space(32.0);
                                ui.horizontal(|ui| {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(self.t("Uninstall", "Hapus Sekarang"))
                                                        .size(13.5)
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(text_warm)
                                                .min_size(Vec2::new(140.0, 36.0))
                                                .corner_radius(CornerRadius::same(9)),
                                            )
                                            .clicked()
                                        {
                                            self.start_uninstall();
                                        }
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(self.t("Cancel", "Batal")).color(text_main),
                                                )
                                                .fill(subtle)
                                                .min_size(Vec2::new(84.0, 36.0))
                                                .corner_radius(CornerRadius::same(9)),
                                            )
                                            .clicked()
                                        {
                                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                        }
                                    });
                                });
                            }
                            (_, Stage::Working) => {
                                ui.add_space(36.0);
                                ui.vertical_centered(|ui| {
                                    draw_fluid_spinner(ui, teal, subtle, 22.0);
                                    ui.add_space(16.0);
                                    ui.label(RichText::new(&self.status_text).size(15.0).strong().color(text_main));
                                    ui.add_space(14.0);
                                    let (bar_r, _) = ui.allocate_exact_size(Vec2::new(360.0, 6.0), egui::Sense::hover());
                                    ui.painter().rect_filled(bar_r, CornerRadius::same(3), subtle);
                                    let fill_w = (bar_r.width() * self.progress.clamp(0.0, 1.0)).max(8.0);
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(bar_r.min, Vec2::new(fill_w, 6.0)),
                                        CornerRadius::same(3),
                                        teal,
                                    );
                                });
                            }
                            (uninst, Stage::Done) => {
                                ui.add_space(24.0);
                                ui.label(
                                    RichText::new(if uninst {
                                        self.t("Storium has been removed.", "Storium udah berhasil dihapus.")
                                    } else {
                                        self.t("Storium is ready!", "Storium siap dipake!")
                                    })
                                    .size(21.0)
                                    .strong()
                                    .color(text_main),
                                );
                                ui.add_space(8.0);
                                if !uninst {
                                    ui.label(
                                        RichText::new(format!(
                                            "{}: {}",
                                            self.t("Installed to", "Terpasang di"),
                                            self.install_dir.display()
                                        ))
                                        .size(12.5)
                                        .color(text_muted),
                                    );
                                    ui.add_space(16.0);
                                    let launch_lbl = self.t("Launch Storium now", "Langsung buka Storium").to_string();
                                    ui.checkbox(
                                        &mut self.launch_after,
                                        RichText::new(launch_lbl).color(text_main),
                                    );
                                }
                                ui.add_space(24.0);
                                ui.horizontal(|ui| {
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui
                                            .add(
                                                egui::Button::new(
                                                    RichText::new(self.t("Finish", "Selesai"))
                                                        .size(13.5)
                                                        .color(Color32::WHITE),
                                                )
                                                .fill(teal)
                                                .min_size(Vec2::new(112.0, 36.0))
                                                .corner_radius(CornerRadius::same(9)),
                                            )
                                            .clicked()
                                        {
                                            if !uninst && self.launch_after {
                                                let exe = self.install_dir.join("storium.exe");
                                                let _ = std::process::Command::new(exe).spawn();
                                            }
                                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                        }
                                    });
                                });
                            }
                            (_, Stage::Failed) => {
                                ui.add_space(24.0);
                                ui.label(
                                    RichText::new(self.t("Installation failed", "Instalasi gagal"))
                                        .size(20.0)
                                        .strong()
                                        .color(text_warm),
                                );
                                ui.add_space(8.0);
                                if let Some(err) = &self.error_text {
                                    ui.label(RichText::new(err).size(12.5).color(text_muted));
                                }
                                ui.add_space(24.0);
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new(self.t("Close", "Tutup")).color(Color32::WHITE))
                                            .fill(teal)
                                            .min_size(Vec2::new(96.0, 34.0))
                                            .corner_radius(CornerRadius::same(8)),
                                    )
                                    .clicked()
                                {
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                            }
                        }
                    });
                });
            });
    }
}

fn desktop_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join("Desktop"))
}

fn start_menu_programs_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(|p| PathBuf::from(p).join("Microsoft").join("Windows").join("Start Menu").join("Programs"))
}

fn create_shortcut(lnk: &Path, target: &Path, work_dir: &Path) -> Result<(), String> {
    let ps = format!(
        "$s=(New-Object -COM WScript.Shell).CreateShortcut('{}');$s.TargetPath='{}';$s.WorkingDirectory='{}';$s.IconLocation='{},0';$s.Save()",
        lnk.display().to_string().replace('\'', "''"),
        target.display().to_string().replace('\'', "''"),
        work_dir.display().to_string().replace('\'', "''"),
        target.display().to_string().replace('\'', "''"),
    );
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).to_string());
    }
    Ok(())
}

fn register_uninstaller(
    install_dir: &Path,
    exe_path: &Path,
    uninst_exe: &Path,
    kb_size: u32,
) -> Result<(), String> {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Storium";
    let uninst_cmd = format!("\"{}\" --uninstall", uninst_exe.display());
    let kb_str = kb_size.to_string();
    let dir_s = install_dir.display().to_string();
    let exe_s = exe_path.display().to_string();
    let entries = [
        ("DisplayName", "REG_SZ", "Storium"),
        ("DisplayVersion", "REG_SZ", APP_VERSION),
        ("Publisher", "REG_SZ", "Storium"),
        ("DisplayIcon", "REG_SZ", exe_s.as_str()),
        ("InstallLocation", "REG_SZ", dir_s.as_str()),
        ("UninstallString", "REG_SZ", uninst_cmd.as_str()),
        ("EstimatedSize", "REG_DWORD", kb_str.as_str()),
        ("NoModify", "REG_DWORD", "1"),
        ("NoRepair", "REG_DWORD", "1"),
    ];
    for (name, ty, val) in entries {
        let out = std::process::Command::new("reg.exe")
            .args(["add", key, "/v", name, "/t", ty, "/d", val, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).to_string());
        }
    }
    Ok(())
}

fn draw_logo(ui: &mut egui::Ui, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    let c = rect.center();
    let r = size * 0.42;
    let pts = vec![
        egui::Pos2::new(c.x, c.y - r),
        egui::Pos2::new(c.x + r, c.y),
        egui::Pos2::new(c.x, c.y + r),
        egui::Pos2::new(c.x - r, c.y),
    ];
    ui.painter().add(egui::Shape::closed_line(pts, Stroke::new(size * 0.16, color)));
}

fn draw_fluid_spinner(ui: &mut egui::Ui, color: Color32, track: Color32, radius: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(radius * 2.4), egui::Sense::hover());
    let c = rect.center();
    let t = ui.input(|i| i.time) as f32;
    let p = ui.painter();
    p.circle_stroke(c, radius, Stroke::new(3.0_f32, track));
    let head = t * 4.4;
    let sweep = 1.6 + 0.9 * (t * 2.1).sin();
    let segs = 28;
    let pts: Vec<egui::Pos2> = (0..=segs)
        .map(|i| {
            let a = head + (i as f32 / segs as f32) * sweep;
            egui::Pos2::new(c.x + radius * a.cos(), c.y + radius * a.sin())
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(3.2_f32, color)));
}

fn load_windows_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf") {
        fonts.font_data.insert("segoe_ui".to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
        if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            fam.insert(0, "segoe_ui".to_owned());
        }
    }
    ctx.set_fonts(fonts);
}

fn save_rgba_png(path: &Path, width: usize, height: usize, rgba: &[u8]) {
    let mut raw = Vec::with_capacity(height * (width * 4 + 1));
    for y in 0..height {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * width * 4..(y + 1) * width * 4]);
    }
    let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = std::io::Write::write_all(&mut enc, &raw);
    let idat = enc.finish().unwrap_or_default();
    let mut out = Vec::new();
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    push_png_chunk(&mut out, b"IHDR", &ihdr);
    push_png_chunk(&mut out, b"IDAT", &idat);
    push_png_chunk(&mut out, b"IEND", &[]);
    let _ = std::fs::write(path, out);
}

fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let mut crc = 0xffffffff_u32;
    for &b in tag.iter().chain(data.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 { (crc >> 1) ^ 0xedb88320 } else { crc >> 1 };
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}

fn apply_dwm_shadow(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    #[repr(C)]
    struct Margins { left: i32, right: i32, top: i32, bottom: i32 }
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: isize, attr: u32, val: *const i32, sz: u32) -> i32;
        fn DwmExtendFrameIntoClientArea(hwnd: isize, margins: *const Margins) -> i32;
    }
    if let Ok(h) = cc.window_handle() {
        if let RawWindowHandle::Win32(w) = h.as_raw() {
            let hwnd = w.hwnd.get();
            unsafe {
                let nc: i32 = 2;
                let _ = DwmSetWindowAttribute(hwnd, 2, &nc, 4);
                let corner: i32 = 2;
                let _ = DwmSetWindowAttribute(hwnd, 33, &corner, 4);
                let m = Margins { left: 1, right: 1, top: 1, bottom: 1 };
                let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
            }
        }
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let uninstall = args.iter().any(|a| a == "--uninstall");
    let screenshot_out = args.windows(2).find(|w| w[0] == "--screenshot").map(|w| PathBuf::from(&w[1]));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Storium Setup")
            .with_decorations(false)
            .with_resizable(false)
            .with_inner_size([600.0, 420.0]),
        ..Default::default()
    };

    eframe::run_native(
        "Storium Setup",
        options,
        Box::new(move |cc| {
            apply_dwm_shadow(cc);
            Ok(Box::new(SetupApp::new(uninstall, screenshot_out, &cc.egui_ctx)))
        }),
    )
}
