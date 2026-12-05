use crate::{
    ShowRequest, UiCommand, UiOptions, UiRequest,
    geometry::{PAD, Rect, SHADOW_MARGIN},
    render::{self, Targets},
    state::{Effect, HitTarget, Key, Mods, UiState},
    text::TextEngine,
    theme,
    thumbs::ThumbnailCache,
};
use clipdeck_core::config::{Config, Theme};
use softbuffer::{Context, Surface};
use std::{
    num::NonZeroU32,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tiny_skia::Pixmap;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize, PhysicalPosition},
    event::{ElementState, Ime, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy, OwnedDisplayHandle},
    keyboard::{Key as WKey, NamedKey},
    platform::{
        wayland::WindowAttributesExtWayland,
        x11::{ActiveEventLoopExtX11, WindowAttributesExtX11},
    },
    window::{CursorIcon, Icon, Window, WindowId},
};

#[derive(Debug)]
pub enum Internal {
    SystemTheme(bool),
    Thumbnail(PathBuf, Option<Pixmap>),
}

struct Popup {
    surface: Surface<OwnedDisplayHandle, Arc<Window>>,
    window: Arc<Window>,
    pixels: Option<Pixmap>,
    opened: Instant,
    last_frame: Instant,
    targets: Targets,
    pointer: Option<(f32, f32)>,
    pressed: Option<HitTarget>,
    drag: Option<f32>,
    drag_started: Option<Instant>,
    cursor: CursorIcon,
    ime_rect: Option<Rect>,
    wheel: Option<(Instant, f32)>,
}
pub struct App {
    popup: Option<Popup>,
    context: Option<Context<OwnedDisplayHandle>>,
    state: UiState,
    options: UiOptions,
    font: TextEngine,
    thumbs: ThumbnailCache,
    dark: bool,
    system_dark: Option<bool>,
    monitor: Option<theme::ThemeMonitor>,
    proxy: EventLoopProxy<UiCommand>,
    requests: Box<dyn FnMut(UiRequest)>,
    mods: Mods,
    window_icon: Option<Icon>,
}

fn load_window_icon() -> Option<Icon> {
    let bytes = include_bytes!("../../../assets/icons/clipdeck-64.png");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    Icon::from_rgba(img.into_raw(), w, h).ok()
}

fn is_gnome_desktop() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_lowercase()
        .contains("gnome")
}

fn cursor_for_target(hit: Option<HitTarget>) -> CursorIcon {
    match hit {
        Some(HitTarget::WindowDrag) => CursorIcon::Grab,
        Some(HitTarget::SettingsInput(_)) => CursorIcon::Text,
        Some(_) => CursorIcon::Pointer,
        None => CursorIcon::Default,
    }
}

impl App {
    pub fn new(
        options: UiOptions,
        requests: Box<dyn FnMut(UiRequest)>,
        proxy: EventLoopProxy<UiCommand>,
    ) -> Self {
        let config = options.config.sanitized();
        let dark = theme::resolve_dark(config.theme, None);
        let monitor = (config.theme == Theme::System && is_gnome_desktop())
            .then(|| theme::ThemeMonitor::start(proxy.clone()))
            .flatten();
        Self {
            popup: None,
            context: None,
            state: UiState::new_with_config(config.clone(), SHADOW_MARGIN),
            options: UiOptions { config },
            font: TextEngine::new(),
            thumbs: ThumbnailCache::new(proxy.clone()),
            dark,
            system_dark: None,
            monitor,
            proxy,
            requests,
            mods: Mods::default(),
            window_icon: load_window_icon(),
        }
    }
    fn show(
        &mut self,
        el: &ActiveEventLoop,
        req: ShowRequest,
        open_settings: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        if self.popup.is_some() {
            if open_settings {
                self.state.open_settings();
            }
            return Ok(());
        }
        if open_settings {
            self.state.on_show_settings();
        } else {
            let effects = self.state.on_show();
            self.apply(effects);
        }
        let f = self.state.frame();
        let mut attrs = Window::default_attributes()
            .with_title("ClipDeck")
            .with_window_icon(self.window_icon.clone())
            .with_inner_size(LogicalSize::new(f.window_w, f.window_h))
            .with_transparent(true)
            .with_decorations(false)
            .with_resizable(false);
        if el.is_x11() {
            attrs = WindowAttributesExtX11::with_name(attrs, "clipdeck", "clipdeck");
            if let Some(a) = req.anchor {
                let scale = el
                    .available_monitors()
                    .find(|m| {
                        let p = m.position();
                        let s = m.size();
                        a.pointer_x >= p.x
                            && a.pointer_y >= p.y
                            && a.pointer_x < p.x + s.width as i32
                            && a.pointer_y < p.y + s.height as i32
                    })
                    .map_or(1., |m| m.scale_factor());
                let p = clipdeck_platform::compute_popup_position(
                    a.pointer_x,
                    a.pointer_y,
                    (f64::from(f.window_w) * scale).round() as i32,
                    (f64::from(f.window_h) * scale).round() as i32,
                    a.workarea,
                );
                attrs = attrs.with_position(PhysicalPosition::new(p.x, p.y));
            }
        } else {
            attrs = WindowAttributesExtWayland::with_name(attrs, "clipdeck", "clipdeck");
        }
        let window = Arc::new(el.create_window(attrs)?);
        window.set_ime_allowed(true);
        let ime_rect = Rect::new(f.search.x + PAD + 32., f.search.y + 5., 2., 28.);
        window.set_ime_cursor_area(
            LogicalPosition::new(ime_rect.x, ime_rect.y),
            LogicalSize::new(ime_rect.w, ime_rect.h),
        );
        let context = match &self.context {
            Some(context) => context,
            None => self
                .context
                .insert(Context::new(el.owned_display_handle())?),
        };
        let surface = Surface::new(context, window.clone())?;
        let now = Instant::now();
        window.request_redraw();
        self.popup = Some(Popup {
            window,
            surface,
            pixels: None,
            opened: now,
            last_frame: now,
            targets: Targets::default(),
            pointer: None,
            pressed: None,
            drag: None,
            drag_started: None,
            cursor: CursorIcon::Default,
            ime_rect: Some(ime_rect),
            wheel: None,
        });
        self.mods = Mods::default();
        self.redraw()
    }
    fn hide(&mut self, restore_focus: bool) {
        if self.popup.take().is_some() {
            self.font.trim_for_hide();
            (self.requests)(UiRequest::Closed { restore_focus });
        }
    }
    fn apply_config(&mut self, config: Config) {
        let config = config.sanitized();
        self.options.config = config.clone();
        match config.theme {
            Theme::System => {
                if self.monitor.is_none() && is_gnome_desktop() {
                    self.monitor = theme::ThemeMonitor::start(self.proxy.clone());
                }
            }
            Theme::Light | Theme::Dark => {
                self.monitor = None;
            }
        }
        self.dark = theme::resolve_dark(config.theme, self.system_dark);
        self.state.on_config_updated(config);
        if let Some(p) = &self.popup {
            let f = self.state.frame();
            let _ = p
                .window
                .request_inner_size(LogicalSize::new(f.window_w, f.window_h));
        }
    }
    fn apply(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Hide { restore_focus } => self.hide(restore_focus),
                Effect::Request(req) => {
                    if let UiRequest::UpdateConfig(cfg) = &req {
                        self.apply_config(cfg.clone());
                    }
                    (self.requests)(req);
                }
            }
        }
    }
    fn redraw(&mut self) -> Result<(), Box<dyn std::error::Error>> {
        if self.state.is_settings() {
            if let Some(p) = &self.popup {
                let f = self.state.frame();
                self.state.settings_height = render::measure_settings_height(
                    &self.state.config,
                    f.content.w,
                    &mut self.font,
                    p.window.scale_factor() as f32,
                );
            }
        }
        let Some(p) = &mut self.popup else {
            return Ok(());
        };
        let now = Instant::now();
        let animated = self
            .state
            .scroll
            .step((now - p.last_frame).as_secs_f32(), self.state.max_scroll());
        p.last_frame = now;
        let size = p.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(());
        };
        if p.pixels
            .as_ref()
            .is_none_or(|b| b.width() != size.width || b.height() != size.height)
        {
            let mode = if p
                .surface
                .supports_alpha_mode(softbuffer::AlphaMode::Premultiplied)
            {
                softbuffer::AlphaMode::Premultiplied
            } else {
                softbuffer::AlphaMode::Opaque
            };
            p.surface.configure(w, h, mode)?;
            p.pixels = Pixmap::new(size.width, size.height);
        }
        let image = p.pixels.as_mut().ok_or("描画領域を確保できません")?;
        p.targets = render::render(
            image,
            &self.state,
            p.window.scale_factor() as f32,
            theme::Palette::for_dark(self.dark),
            &mut self.font,
            &mut self.thumbs,
        );
        let hover = p.pointer.and_then(|(x, y)| p.targets.hit(x, y));
        let hover_changed = hover != self.state.hover;
        self.state.hover = hover;
        let cursor = cursor_for_target(hover);
        if cursor != p.cursor {
            p.cursor = cursor;
            p.window.set_cursor(cursor);
        }
        let next_ime = if self.state.settings_active_input().is_some() {
            p.targets.active_input_rect
        } else if self.state.is_settings() {
            None
        } else {
            let f = self.state.frame();
            Some(Rect::new(f.search.x + PAD + 32., f.search.y + 5., 2., 28.))
        };
        if next_ime != p.ime_rect {
            p.ime_rect = next_ime;
            if let Some(r) = next_ime {
                p.window.set_ime_cursor_area(
                    LogicalPosition::new(r.x, r.y),
                    LogicalSize::new(r.w.max(2.), r.h.max(20.)),
                );
            }
        }
        let translucent = p.surface.alpha_mode().is_premultiplied();
        let fade = (p.opened.elapsed().as_secs_f32() / 0.075).min(1.);
        let opacity = (224. + fade * 31.).round() as u16;
        let mut buf = p.surface.next_buffer()?;
        if opacity >= 255 {
            for (row, source) in buf
                .pixel_rows()
                .zip(image.pixels().chunks_exact(size.width as usize))
            {
                if translucent {
                    for (dst, src) in row.iter_mut().zip(source) {
                        *dst = softbuffer::Pixel::new_rgba(
                            src.red(),
                            src.green(),
                            src.blue(),
                            src.alpha(),
                        );
                    }
                } else {
                    for (dst, src) in row.iter_mut().zip(source) {
                        *dst =
                            softbuffer::Pixel::new_rgba(src.red(), src.green(), src.blue(), 255);
                    }
                }
            }
        } else {
            let blend = |v: u8| {
                let t = u16::from(v) * opacity + 128;
                ((t + (t >> 8)) >> 8) as u8
            };
            for (row, source) in buf
                .pixel_rows()
                .zip(image.pixels().chunks_exact(size.width as usize))
            {
                for (dst, src) in row.iter_mut().zip(source) {
                    *dst = softbuffer::Pixel::new_rgba(
                        blend(src.red()),
                        blend(src.green()),
                        blend(src.blue()),
                        if translucent { blend(src.alpha()) } else { 255 },
                    );
                }
            }
        }
        p.window.pre_present_notify();
        buf.present()?;
        if animated || hover_changed || fade < 1. {
            p.window.request_redraw();
        }
        Ok(())
    }
}
impl ApplicationHandler<UiCommand> for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        el.set_control_flow(ControlFlow::Wait);
    }
    fn user_event(&mut self, el: &ActiveEventLoop, event: UiCommand) {
        match event {
            UiCommand::Quit => {
                el.exit();
                return;
            }
            UiCommand::Toggle(_) if self.popup.is_some() => self.hide(true),
            UiCommand::Toggle(req) | UiCommand::Show(req) => {
                if let Err(e) = self.show(el, req, false) {
                    eprintln!("ポップアップを開けません: {e}");
                }
            }
            UiCommand::OpenSettings(req) => {
                if let Err(e) = self.show(el, req, true) {
                    eprintln!("設定画面を開けません: {e}");
                }
            }
            UiCommand::Hide => self.hide(true),
            UiCommand::Items { request_id, items } => {
                if !self.state.on_items(request_id, items) {
                    return;
                }
            }
            UiCommand::RefreshItems => {
                if self.popup.is_some() && !self.state.is_settings() && self.state.is_list_tab() {
                    let req = self.state.request_list();
                    self.apply(vec![req]);
                } else if self.popup.is_none() {
                    self.state.list_request_id = self.state.list_request_id.wrapping_add(1);
                    self.state.on_items(self.state.list_request_id, Vec::new());
                }
            }
            UiCommand::RecentExpressions { kind, values } => self.state.on_recent(kind, values),
            UiCommand::Internal(crate::InternalEvent(Internal::SystemTheme(dark))) => {
                self.system_dark = Some(dark);
                self.dark = theme::resolve_dark(self.options.config.theme, self.system_dark);
            }
            UiCommand::Paused(value) => self.state.paused = value,
            UiCommand::ConfigUpdated(cfg) => self.apply_config(cfg),
            UiCommand::Internal(crate::InternalEvent(Internal::Thumbnail(path, image))) => {
                self.thumbs.complete(path, image)
            }
        }
        if let Some(p) = &self.popup {
            p.window.request_redraw();
        }
    }
    fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(p) = &mut self.popup else { return };
        if p.window.id() != id {
            return;
        }
        let mut effects = Vec::new();
        match event {
            WindowEvent::RedrawRequested => {
                if let Err(e) = self.redraw() {
                    eprintln!("描画できません: {e}");
                    self.hide(true);
                }
                return;
            }
            WindowEvent::Focused(false)
                if p.opened.elapsed() >= Duration::from_millis(120)
                    && p.drag_started
                        .is_none_or(|t| t.elapsed() >= Duration::from_millis(150)) =>
            {
                self.hide(false);
                return;
            }
            WindowEvent::CloseRequested => {
                self.hide(true);
                return;
            }
            WindowEvent::ThemeChanged(t) if self.monitor.is_none() => {
                self.system_dark = Some(t == winit::window::Theme::Dark);
                self.dark = theme::resolve_dark(self.options.config.theme, self.system_dark);
            }
            WindowEvent::ModifiersChanged(m) => {
                let m = m.state();
                self.mods = Mods {
                    ctrl: m.control_key(),
                    alt: m.alt_key(),
                    shift: m.shift_key(),
                };
                return;
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } if event.state == ElementState::Pressed => {
                let key = match &event.logical_key {
                    WKey::Named(k) => match k {
                        NamedKey::ArrowUp => Some(Key::Up),
                        NamedKey::ArrowDown => Some(Key::Down),
                        NamedKey::ArrowLeft => Some(Key::Left),
                        NamedKey::ArrowRight => Some(Key::Right),
                        NamedKey::Enter => Some(Key::Enter),
                        NamedKey::Escape => Some(Key::Escape),
                        NamedKey::Backspace => Some(Key::Backspace),
                        NamedKey::Delete => Some(Key::Delete),
                        NamedKey::Tab => Some(Key::Tab),
                        _ => None,
                    },
                    WKey::Character(v) if self.mods.ctrl || self.mods.alt => {
                        v.chars().next().map(|c| {
                            c.to_digit(10)
                                .map_or(Key::Letter(c.to_ascii_lowercase()), |d| {
                                    Key::Digit(d as u8)
                                })
                        })
                    }
                    _ => None,
                };
                if let Some(key) = key {
                    effects = self.state.key(key, self.mods);
                } else if !self.mods.alt && !self.mods.ctrl && self.state.preedit.is_none() {
                    if let Some(t) = event.text.filter(|t| !t.chars().any(char::is_control)) {
                        effects = self.state.insert_text(&t);
                    }
                }
            }
            WindowEvent::Ime(Ime::Preedit(t, c)) => self.state.set_preedit(t, c),
            WindowEvent::Ime(Ime::Disabled) => self.state.preedit = None,
            WindowEvent::Ime(Ime::Commit(t)) => {
                self.state.preedit = None;
                effects = self.state.insert_text(&t);
            }
            WindowEvent::CursorLeft { .. } => {
                p.pointer = None;
                self.state.hover = None;
                if p.cursor != CursorIcon::Default {
                    p.cursor = CursorIcon::Default;
                    p.window.set_cursor(CursorIcon::Default);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                p.drag_started = None;
                let pos = position.to_logical::<f32>(p.window.scale_factor());
                p.pointer = Some((pos.x, pos.y));
                if let Some((grab, r)) = p.drag.zip(p.targets.scrollbar) {
                    let c = self.state.frame().content;
                    let max = self.state.max_scroll();
                    self.state.scroll.reset();
                    self.state.scroll.offset =
                        ((pos.y - grab - c.y) / (c.h - r.h) * max).clamp(0., max);
                    self.state.scroll.target = self.state.scroll.offset;
                } else {
                    let h = p.targets.hit(pos.x, pos.y);
                    let cursor = cursor_for_target(h);
                    if cursor != p.cursor {
                        p.cursor = cursor;
                        p.window.set_cursor(cursor);
                    }
                    if h == self.state.hover {
                        return;
                    }
                    self.state.hover = h;
                }
            }
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => {
                let target = p.pointer.and_then(|(x, y)| p.targets.hit(x, y));
                if state == ElementState::Pressed {
                    if target == Some(HitTarget::WindowDrag) {
                        let _ = p.window.drag_window();
                        p.pressed = None;
                        p.drag = None;
                        p.drag_started = Some(Instant::now());
                        return;
                    }
                    p.pressed = target;
                    if let Some(((x, y), r)) = p.pointer.zip(p.targets.scrollbar) {
                        if r.inset(-2., 0.).contains(x, y) {
                            p.drag = Some(y - r.y);
                        }
                    }
                } else {
                    p.drag_started = None;
                    if p.drag.take().is_none() && target == p.pressed.take() {
                        if let Some(hit) = target {
                            effects = self.state.click(hit);
                        }
                    }
                }
            }
            WindowEvent::MouseWheel { delta, phase, .. } => match delta {
                MouseScrollDelta::LineDelta(_, n) => self.state.scroll_lines(n),
                MouseScrollDelta::PixelDelta(pos) => {
                    let now = Instant::now();
                    let dy = pos.to_logical::<f32>(p.window.scale_factor()).y;
                    if phase == TouchPhase::Ended {
                        if let Some((last, speed)) = p.wheel.take() {
                            if now - last < Duration::from_millis(80) {
                                self.state.fling(speed);
                            }
                        }
                    } else {
                        let speed = p
                            .wheel
                            .map_or(0., |(last, _)| dy / (now - last).as_secs_f32().max(0.008));
                        p.wheel = Some((now, speed));
                        self.state.scroll_pixels(dy);
                    }
                }
            },
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {}
            _ => return,
        }
        self.apply(effects);
        if let Some(p) = &self.popup {
            p.window.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_window_icon_decodes() {
        assert!(load_window_icon().is_some());
    }
}
