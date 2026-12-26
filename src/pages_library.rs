use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use eframe::egui::{
    self, Align, Align2, Color32, Painter, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2,
};

use crate::i18n;
use crate::images::{IconColor, ImageCache};
use crate::model::*;
use crate::state::{
    App, MenuTarget, Mix, RadarRelease, RadarTrack, ShelfScrollState, SongSort, SongSortColumn,
    SongSortDir, StatusNote, WrappedAlbum, WrappedArtist, WrappedGenre, WrappedSong, WrappedState,
};
use crate::theme::{self, Theme};
use crate::widgets;

const SONGS_PAGE_SIZE: usize = 50;
const ALBUMS_PAGE_SIZE: usize = 30;
const ARTISTS_PAGE_SIZE: usize = 30;
const FAVORITES_PAGE_SIZE: usize = 100;

enum ShelfData<'a> {
    Albums(&'a [Album]),
    Artists(&'a [Artist]),
    Songs(&'a [Song]),
}

impl ShelfData<'_> {
    fn len(&self) -> usize {
        match self {
            ShelfData::Albums(v) => v.len(),
            ShelfData::Artists(v) => v.len(),
            ShelfData::Songs(v) => v.len(),
        }
    }
}

fn cached_snapshot<T: Send + Sync + 'static>(
    ctx: &egui::Context,
    id: egui::Id,
    sig: u64,
    build: impl FnOnce() -> T,
) -> Arc<T> {
    if let Some((cached_sig, value)) = ctx.data(|d| d.get_temp::<(u64, Arc<T>)>(id)) {
        if cached_sig == sig {
            return value;
        }
    }
    let value = Arc::new(build());
    ctx.data_mut(|d| d.insert_temp(id, (sig, value.clone())));
    value
}

fn hash_artist_refs(h: &mut DefaultHasher, refs: &[ArtistRef]) {
    refs.len().hash(h);
    for a in refs {
        a.id.hash(h);
        a.name.hash(h);
    }
}

fn hash_song(h: &mut DefaultHasher, s: &Song) {
    s.id.hash(h);
    s.title.hash(h);
    s.album.hash(h);
    s.album_id.hash(h);
    s.artist.hash(h);
    s.artist_id.hash(h);
    hash_artist_refs(h, &s.artists);
    s.cover_art.hash(h);
    s.duration.hash(h);
    s.user_rating.hash(h);
    s.starred.hash(h);
}

fn hash_album(h: &mut DefaultHasher, a: &Album) {
    a.id.hash(h);
    a.name.hash(h);
    a.artist.hash(h);
    a.artist_id.hash(h);
    hash_artist_refs(h, &a.artists);
    a.cover_art.hash(h);
    a.song_count.hash(h);
    a.year.hash(h);
    a.starred.hash(h);
    a.play_count.hash(h);
}

fn hash_artist(h: &mut DefaultHasher, a: &Artist) {
    a.id.hash(h);
    a.name.hash(h);
    a.cover_art.hash(h);
    a.album_count.hash(h);
    a.starred.hash(h);
    a.play_count.hash(h);
}

struct HomeSnapshot {
    newest: Vec<Album>,
    recent: Vec<Album>,
    frequent: Vec<Album>,
    random: Vec<Album>,
    fav_artists: Vec<Artist>,
    fav_songs: Vec<Song>,
    order: Vec<String>,
    error: String,
}

fn home_snapshot(ctx: &egui::Context, app: &App) -> Arc<HomeSnapshot> {
    let mut h = DefaultHasher::new();
    for list in [&app.home.newest, &app.home.recent, &app.home.frequent, &app.home.random] {
        list.len().hash(&mut h);
        for a in list { hash_album(&mut h, a); }
    }
    app.home.error.hash(&mut h);
    app.starred.artists.len().hash(&mut h);
    for a in &app.starred.artists { hash_artist(&mut h, a); }
    app.starred.songs.len().hash(&mut h);
    for s in &app.starred.songs { hash_song(&mut h, s); }
    app.cfg.home_section_order.hash(&mut h);
    let sig = h.finish();
    cached_snapshot(ctx, egui::Id::new("aura_home_snapshot"), sig, || HomeSnapshot {
        newest: app.home.newest.clone(),
        recent: app.home.recent.clone(),
        frequent: app.home.frequent.clone(),
        random: app.home.random.clone(),
        fav_artists: app.starred.artists.clone(),
        fav_songs: app.starred.songs.clone(),
        order: app.cfg.home_section_order.clone(),
        error: app.home.error.clone(),
    })
}

struct MadeSnapshot {
    mixes: Vec<Mix>,
}

fn made_snapshot(ctx: &egui::Context, app: &App) -> Arc<MadeSnapshot> {
    let mut h = DefaultHasher::new();
    app.mixes_nonce.hash(&mut h);
    app.mixes_ready.hash(&mut h);
    app.mixes.len().hash(&mut h);
    for m in &app.mixes {
        m.id.hash(&mut h);
        m.kind.hash(&mut h);
        m.title.hash(&mut h);
        m.subtitle.hash(&mut h);
        m.category.hash(&mut h);
        m.template_seed.hash(&mut h);
        m.duration_seconds.hash(&mut h);
        m.cover_ids.hash(&mut h);
        m.palette.hash(&mut h);
        m.accent.hash(&mut h);
        m.songs.len().hash(&mut h);
        for song in &m.songs {
            song.id.hash(&mut h);
        }
    }
    let sig = h.finish();
    cached_snapshot(ctx, egui::Id::new("aura_made_snapshot"), sig, || MadeSnapshot {
        mixes: app.mixes.clone(),
    })
}

struct WrappedSnapshot {
    state: WrappedState,
    songs: Vec<WrappedSong>,
    artists: Vec<WrappedArtist>,
    albums: Vec<WrappedAlbum>,
    genres: Vec<WrappedGenre>,
}

fn wrapped_snapshot(ctx: &egui::Context, app: &App) -> Arc<WrappedSnapshot> {
    let w = &app.wrapped;
    let mut h = DefaultHasher::new();
    w.kind.hash(&mut h);
    w.year.hash(&mut h);
    w.month.hash(&mut h);
    w.total_plays.hash(&mut h);
    w.total_minutes.hash(&mut h);
    w.total_duration_seconds.hash(&mut h);
    w.has_data.hash(&mut h);
    w.unique_songs.hash(&mut h);
    w.unique_artists.hash(&mut h);
    w.unique_albums.hash(&mut h);
    w.unique_genres.hash(&mut h);
    w.favorite_genre.hash(&mut h);
    w.favorite_artist.hash(&mut h);
    w.personality.hash(&mut h);
    w.top_songs.hash(&mut h);
    w.top_artists.hash(&mut h);
    w.top_albums.hash(&mut h);
    w.top_genres.hash(&mut h);
    for x in &w.top_songs_detail {
        x.id.hash(&mut h); x.name.hash(&mut h); x.artist.hash(&mut h); x.artist_id.hash(&mut h);
        x.cover_art.hash(&mut h); x.plays.hash(&mut h); x.seconds.hash(&mut h);
    }
    for x in &w.top_artists_detail {
        x.id.hash(&mut h); x.name.hash(&mut h); x.cover_art.hash(&mut h); x.plays.hash(&mut h); x.seconds.hash(&mut h);
    }
    for x in &w.top_albums_detail {
        x.id.hash(&mut h); x.name.hash(&mut h); x.artist.hash(&mut h); x.artist_id.hash(&mut h);
        x.cover_art.hash(&mut h); x.plays.hash(&mut h); x.seconds.hash(&mut h);
    }
    for x in &w.top_genres_detail {
        x.id.hash(&mut h); x.name.hash(&mut h); x.plays.hash(&mut h); x.seconds.hash(&mut h);
    }
    let sig = h.finish();
    cached_snapshot(ctx, egui::Id::new("aura_wrapped_snapshot"), sig, || {
        let state = app.wrapped.clone();
        let songs = if !state.top_songs_detail.is_empty() {
            state.top_songs_detail.clone()
        } else {
            state.top_songs.iter().map(|(name, artist, plays)| WrappedSong {
                name: name.clone(), artist: artist.clone(), plays: *plays, ..Default::default()
            }).collect()
        };
        let artists = if !state.top_artists_detail.is_empty() {
            state.top_artists_detail.clone()
        } else {
            state.top_artists.iter().map(|(name, plays)| WrappedArtist {
                name: name.clone(), plays: *plays, ..Default::default()
            }).collect()
        };
        let albums = if !state.top_albums_detail.is_empty() {
            state.top_albums_detail.clone()
        } else {
            state.top_albums.iter().map(|(name, artist, plays)| WrappedAlbum {
                name: name.clone(), artist: artist.clone(), plays: *plays, ..Default::default()
            }).collect()
        };
        let genres = if !state.top_genres_detail.is_empty() {
            state.top_genres_detail.clone()
        } else {
            state.top_genres.iter().map(|(name, plays)| WrappedGenre {
                name: name.clone(), plays: *plays, ..Default::default()
            }).collect()
        };
        WrappedSnapshot { state, songs, artists, albums, genres }
    })
}

struct RadarSnapshot {
    releases: Vec<RadarRelease>,
}

fn radar_snapshot(ctx: &egui::Context, app: &App) -> Arc<RadarSnapshot> {
    let mut h = DefaultHasher::new();
    app.radar_releases.len().hash(&mut h);
    for r in &app.radar_releases {
        r.id.hash(&mut h); r.title.hash(&mut h); r.artist_name.hash(&mut h);
        r.artist_id.hash(&mut h); r.released.hash(&mut h); r.kind.hash(&mut h);
        r.cover.hash(&mut h); r.link.hash(&mut h); r.in_library.hash(&mut h);
        r.lacking.hash(&mut h);
    }
    let sig = h.finish();
    cached_snapshot(ctx, egui::Id::new("aura_radar_snapshot"), sig, || RadarSnapshot {
        releases: app.radar_releases.clone(),
    })
}

enum ShelfAction {
    None,
    Refresh,
    Prev,
    Next,
}

struct FlowBtn<'a> {
    label: &'a str,
    icon: Option<&'a str>,
    w: f32,
    accent: bool,
}

pub fn draw_library_page(app: &mut App, ui: &mut Ui, rect: Rect) -> bool {
    let route = app.route.clone();
    if route == Route::Settings || route == Route::Downloads {
        return false;
    }
    let th = app.theme();
    let vh = ui.ctx().screen_rect().height().max(rect.height());
    let sc = (vh / 900.0).clamp(0.66, 1.0);
    let is_detail = matches!(route, Route::Detail(..));
    sub_ui(ui, rect, |ui| match route {
        Route::Home => draw_home(app, ui, rect, &th, sc),
        Route::Songs => draw_songs(app, ui, rect, &th, sc),
        Route::Albums => draw_albums(app, ui, rect, &th, sc),
        Route::Artists => draw_artists(app, ui, rect, &th, sc),
        Route::Favorites => draw_favorites(app, ui, rect, &th, sc),
        Route::Playlists => draw_playlists(app, ui, rect, &th, sc),
        Route::Search => draw_search(app, ui, rect, &th, sc),
        Route::Detail(kind, id) => draw_detail(app, ui, rect, &th, sc, kind, id),
        Route::Made => draw_made(app, ui, rect, &th, sc),
        Route::Wrapped => draw_wrapped(app, ui, rect, &th, sc),
        Route::Radar => draw_radar(app, ui, rect, &th, sc),
        Route::Settings | Route::Downloads => {}
    });
    if is_detail {
        draw_pinned_back(app, ui, rect, &th);
    }
    true
}

// ---------------------------------------------------------------------------
// Generic helpers
// ---------------------------------------------------------------------------

fn songs_label(n: usize) -> String {
    i18n::nsongs(n)
}

fn albums_label(n: usize) -> String {
    i18n::nalbums(n)
}

fn current_year() -> i32 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    1970 + (secs / 31_557_600) as i32
}

fn pointer_in(ui: &Ui, rect: Rect) -> bool {
    // Respect the current clip rect and layer stack, so clipped content (for
    // example rows hidden under the bottom player bar) cannot react to hover.
    ui.rect_contains_pointer(rect)
}

fn rect_hover_t(ui: &Ui, rect: Rect, hovered: bool) -> f32 {
    let id = egui::Id::new((
        "aura_rect_hover",
        rect.min.x.round() as i32,
        rect.min.y.round() as i32,
        rect.max.x.round() as i32,
        rect.max.y.round() as i32,
    ));
    theme::animate_hover(ui.ctx(), id, hovered)
}

fn open_menu(app: &mut App, ui: &Ui, target: MenuTarget, fallback: Pos2) {
    app.ui.menu = Some(target);
    app.ui.menu_pos = ui.ctx().pointer_interact_pos().unwrap_or(fallback);
}

/// Create a clipped child ui with an explicit top-down layout.
fn sub_ui<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            ui.set_clip_rect(rect);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            add(ui)
        },
    )
    .inner
}

/// Absolute child ui: paints/interacts inside `rect` without advancing the
/// parent cursor (the egui equivalent of Gio's `withRect`). Egui's
/// `allocate_rect` moves the parent cursor back to the allocated widget's
/// bottom edge, which caused headers/pagers and grids to overlap in flow
/// layouts; using a standalone child isolates those allocations.
fn abs_ui_clip<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let clip = ui.clip_rect().intersect(rect);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(clip);
    child.spacing_mut().item_spacing = Vec2::ZERO;
    add(&mut child)
}

fn abs_ui_clip_bleed<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    let clip = rect.expand2(Vec2::new(16.0, 8.0)).intersect(ui.clip_rect());
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(clip);
    child.spacing_mut().item_spacing = Vec2::ZERO;
    add(&mut child)
}

fn abs_ui<R>(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui) -> R) -> R {
    abs_ui_clip(ui, rect.expand(14.0), add)
}

fn vavin_line_h(size: f32) -> f32 {
    (0.903 * size).ceil() + (0.297 * size).ceil()
}

fn body_line_h(size: f32) -> f32 {
    (0.944824 * size).ceil() + (0.2109375 * size).ceil()
}

fn flow_text_top(ui: &Ui, x: f32, y: f32, text: &str, size: f32, heading: bool, color: Color32) {
    if text.is_empty() {
        return;
    }
    let font = if heading {
        widgets::heading_font(size)
    } else {
        widgets::font(size)
    };
    ui.painter()
        .text(pos2(x, y), Align2::LEFT_TOP, text, font, color);
}

fn flow_text_wrap(
    ui: &Ui,
    x: f32,
    y: f32,
    text: &str,
    size: f32,
    heading: bool,
    color: Color32,
    max_w: f32,
) -> usize {
    if text.is_empty() {
        return 0;
    }
    let font = if heading {
        widgets::heading_font(size)
    } else {
        widgets::font(size)
    };
    let painter = ui.painter().clone();
    let galley = painter.layout(text.to_string(), font, color, max_w.max(10.0));
    let lines = galley.rows.len().max(1);
    painter.galley(pos2(x, y), galley, color);
    lines
}

/// Single-line text aligned like Gio's `drawTextRow`: the label's line box
/// (estimated at 1.35 * size) is vertically centred inside `rect`.
fn draw_row_text(
    ui: &Ui,
    rect: Rect,
    text: &str,
    size: f32,
    color: Color32,
    ax: Align,
    bold: bool,
    truncate: bool,
) {
    if rect.width() <= 1.0 || rect.height() <= 1.0 || text.is_empty() {
        return;
    }
    let font = if bold { widgets::bold_font(size) } else { widgets::font(size) };
    let shown: Cow<'_, str> = if truncate {
        widgets::truncate_to_width_cow(ui, text, font.clone(), rect.width())
    } else {
        Cow::Borrowed(text)
    };
    if shown.is_empty() {
        return;
    }
    let y = rect.top() + (rect.height() - size * 1.35) / 2.0;
    let (x, align) = match ax {
        Align::Min => (rect.left(), Align2::LEFT_TOP),
        Align::Center => (rect.center().x, Align2::CENTER_TOP),
        Align::Max => (rect.right(), Align2::RIGHT_TOP),
    };
    let ui_clip = ui.clip_rect();
    let clip = ui_clip.intersect(Rect::from_min_max(
        pos2(rect.left(), ui_clip.top()),
        pos2(rect.right(), ui_clip.bottom()),
    ));
    if clip.width() <= 0.5 {
        return;
    }
    let painter = ui.painter().with_clip_rect(clip);
    let pos = pos2(x, y);
    painter.text(pos, align, shown.as_ref(), font, color);
}

/// Top-aligned single-line text (used where Gio uses `drawTextCentered`).
fn draw_top_text(
    ui: &Ui,
    rect: Rect,
    text: &str,
    size: f32,
    color: Color32,
    ax: Align,
    bold: bool,
    truncate: bool,
) {
    if rect.width() <= 1.0 || text.is_empty() {
        return;
    }
    let font = if bold { widgets::bold_font(size) } else { widgets::font(size) };
    let shown: Cow<'_, str> = if truncate {
        widgets::truncate_to_width_cow(ui, text, font.clone(), rect.width())
    } else {
        Cow::Borrowed(text)
    };
    if shown.is_empty() {
        return;
    }
    let (x, align) = match ax {
        Align::Min => (rect.left(), Align2::LEFT_TOP),
        Align::Center => (rect.center().x, Align2::CENTER_TOP),
        Align::Max => (rect.right(), Align2::RIGHT_TOP),
    };
    let ui_clip = ui.clip_rect();
    let clip = ui_clip.intersect(Rect::from_min_max(
        pos2(rect.left(), ui_clip.top()),
        pos2(rect.right(), ui_clip.bottom()),
    ));
    if clip.width() <= 0.5 {
        return;
    }
    let painter = ui.painter().with_clip_rect(clip);
    let pos = pos2(x, rect.top());
    painter.text(pos, align, shown.as_ref(), font, color);
}

fn draw_top_heading(ui: &Ui, rect: Rect, text: &str, size: f32, color: Color32, ax: Align) {
    if rect.width() <= 1.0 || text.is_empty() {
        return;
    }
    let font = widgets::heading_font(size);
    let (x, align) = match ax {
        Align::Min => (rect.left(), Align2::LEFT_TOP),
        Align::Center => (rect.center().x, Align2::CENTER_TOP),
        Align::Max => (rect.right(), Align2::RIGHT_TOP),
    };
    let ui_clip = ui.clip_rect();
    let clip = ui_clip.intersect(Rect::from_min_max(
        pos2(rect.left(), ui_clip.top()),
        pos2(rect.right(), ui_clip.bottom()),
    ));
    if clip.width() <= 0.5 {
        return;
    }
    let painter = ui.painter().with_clip_rect(clip);
    painter.text(pos2(x, rect.top()), align, text, font, color);
}

/// Draws empty-state copy; `text` must be static UI copy because it is
/// translated through the dictionary.
fn draw_empty_msg(ui: &Ui, x: f32, y: f32, w: f32, text: &str, th: &Theme) -> f32 {
    draw_empty_msg_raw(ui, x, y, w, i18n::t(text), th)
}

/// Draws pre-localized or dynamic empty-state text without translating it.
fn draw_empty_msg_raw(ui: &Ui, x: f32, y: f32, w: f32, text: &str, th: &Theme) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let max_w = w.min(760.0).max(60.0);
    let painter = ui.painter().clone();
    let galley = painter.layout(text.to_string(), widgets::font(16.0), th.text_dim, max_w);
    let lines = galley.rows.len().max(1) as f32;
    painter.galley(pos2(x, y), galley, th.text_dim);
    lines * body_line_h(16.0)
}

/// Static UI empty-message helper (translated).
fn empty_message(ui: &mut Ui, th: &Theme, text: &str) {
    let text = i18n::t(text);
    let origin = ui.cursor().min;
    let w = ui.available_width().min(760.0).max(60.0);
    let h = draw_empty_msg_raw(ui, origin.x, origin.y, w, text, th);
    ui.add_space(h + 8.0);
}

fn draw_error_banner(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    err: &str,
    retry_label: &str,
) -> bool {
    let retry_label = i18n::t(retry_label);
    let h = 66.0;
    let rect = Rect::from_min_size(origin, vec2(w.max(80.0), h));
    let painter = ui.painter().clone();
    theme::fill_rrect(
        &painter,
        rect,
        10.0,
        Color32::from_rgba_unmultiplied(0x3A, 0x16, 0x1C, 0xB8),
    );
    theme::stroke_rrect(
        &painter,
        rect.shrink(0.5),
        10.0,
        1.0,
        Color32::from_rgba_unmultiplied(0xFF, 0x8A, 0x9A, 0x50),
    );
    let btn_w = if retry_label.is_empty() { 0.0 } else { 132.0 };
    // `err` is a dynamic server/backend error string; only the surrounding
    // template is UI copy and may be translated.
    let msg = i18n::tf("Could not load: {}", &[err]);
    draw_row_text(
        ui,
        Rect::from_min_max(
            pos2(rect.left() + 18.0, rect.top()),
            pos2(rect.right() - btn_w - 18.0, rect.bottom()),
        ),
        &msg,
        15.0,
        th.text,
        Align::Min,
        false,
        true,
    );
    let mut clicked = false;
    if btn_w > 0.0 {
        let btn_rect = Rect::from_min_size(
            pos2(rect.right() - btn_w - 10.0, rect.center().y - 19.0),
            vec2(btn_w, 38.0),
        );
        clicked = abs_ui(ui, btn_rect, |ui| {
            go_button(app, ui, th, btn_rect, retry_label, None, false, 15.0, false)
        });
    }
    clicked
}

fn error_banner(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    err: &str,
    retry_label: &str,
) -> bool {
    let clicked = draw_error_banner(app, ui, th, origin, w, err, retry_label);
    ui.add_space(66.0);
    clicked
}

fn paint_texture(ui: &Ui, tex: egui::TextureId, rect: Rect) {
    let mut mesh = egui::Mesh::with_texture(tex);
    mesh.add_rect_with_uv(
        rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::WHITE,
    );
    ui.painter()
        .with_clip_rect(rect)
        .add(egui::Shape::mesh(mesh));
}

fn paint_star(painter: &Painter, center: Pos2, r: f32, color: Color32) {
    let mut pts = [Pos2::ZERO; 10];
    for i in 0..10 {
        let ang = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let rr = if i % 2 == 0 { r } else { r * 0.45 };
        pts[i] = Pos2::new(center.x + ang.cos() * rr, center.y + ang.sin() * rr);
    }
    let inner: Vec<Pos2> = (0..5).map(|k| pts[2 * k + 1]).collect();
    painter.add(egui::Shape::convex_polygon(inner, color, Stroke::NONE));
    for k in 0..5 {
        let tip = pts[2 * k];
        let left = pts[(2 * k + 9) % 10];
        let right = pts[(2 * k + 1) % 10];
        painter.add(egui::Shape::convex_polygon(
            vec![tip, left, right],
            color,
            Stroke::NONE,
        ));
    }
}

fn paint_heart_filled(painter: &Painter, rect: Rect, color: Color32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let w = rect.width();
    let h = rect.height();
    let r = w * 0.235;
    painter.circle_filled(
        pos2(rect.left() + w * 0.29, rect.top() + h * 0.33),
        r,
        color,
    );
    painter.circle_filled(
        pos2(rect.left() + w * 0.71, rect.top() + h * 0.33),
        r,
        color,
    );
    let pts = vec![
        pos2(rect.left() + w * 0.075, rect.top() + h * 0.36),
        pos2(rect.left() + w * 0.925, rect.top() + h * 0.36),
        pos2(rect.left() + w * 0.5, rect.top() + h * 0.93),
    ];
    painter.add(egui::Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// Paints an album name like an inline artist link: hover accent, pointer
/// cursor and truncation, returning true when clicked.
pub(crate) fn draw_album_link(ui: &mut Ui, th: &Theme, rect: Rect, album: &str) -> bool {
    if rect.width() <= 4.0 || rect.height() <= 2.0 || album.trim().is_empty() {
        return false;
    }
    let resp = ui.allocate_rect(rect, Sense::click());
    let hovered = pointer_in(ui, rect) || resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let ht = theme::animate_hover(ui.ctx(), resp.id, hovered);
    let col = theme::lerp_color(th.text_dim, th.accent, ht);
    draw_row_text(ui, rect, album, 13.0, col, Align::Min, false, true);
    resp.clicked()
}

/// Returns (album_x, artist_x, rating_x, time_x) for the five-column track
/// table (Title | Album | Artist | Rating | Time), responsive to width.
pub(crate) fn track_columns_trailing(w: f32, trailing: f32) -> (f32, f32, f32, f32) {
    let time_w = 52.0;
    let rating_w = 92.0;
    let time_x = (w - trailing - time_w).max(1.0);
    let rating_x = (time_x - rating_w).max(1.0);
    let available = (rating_x - 60.0).max(120.0);
    let mut album_w = (available * 0.30).clamp(96.0, 220.0);
    let mut artist_w = (available * 0.28).clamp(90.0, 190.0);
    let min_title = (available * 0.35).clamp(60.0, 220.0);
    let rest = (available - min_title).max(40.0);
    let sum = album_w + artist_w;
    if sum > rest && sum > 0.0 {
        let scale = rest / sum;
        album_w *= scale;
        artist_w *= scale;
    }
    let artist_x = rating_x - artist_w;
    let album_x = artist_x - album_w;
    (album_x.max(60.0), artist_x, rating_x, time_x)
}

fn track_play_button_size(row_h: f32) -> f32 {
    (27.0f32).min((row_h - 10.0).max(18.0)).max(18.0)
}

/// Circular accent play button centered at `center`. Returns true when clicked.
fn circle_play(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    center: Pos2,
    size: f32,
    icon_size: f32,
    alpha: f32,
) -> bool {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.01 { return false; }
    let size = size.max(18.0);
    let rect = Rect::from_center_size(center, Vec2::splat(size));
    let play_id = egui::Id::new((
        "aura_circle_play",
        center.x.to_bits(),
        center.y.to_bits(),
        size.to_bits(),
    ));
    let resp = ui.interact(rect, play_id, Sense::click());
    let hovered = pointer_in(ui, rect) || resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let hover_t = theme::animate_hover(ui.ctx(), resp.id, hovered);
    let bg = theme::lerp_color(th.accent, th.text, 0.10 * hover_t);
    let bx = theme::with_alpha(bg, (bg.a() as f32 * alpha).round() as u8);
    let painter = ui.painter().clone();
    painter.circle_filled(center, size * 0.5, bx);
    widgets::paint_icon_centered_alpha(
        ui,
        &mut app.images,
        rect,
        "play",
        icon_size,
        th.accent_fg,
        alpha,
    );
    resp.clicked()
}

fn cover_play_button_size(cover: f32) -> f32 {
    (cover * 32.0 / 100.0).clamp(28.0, 46.0).min(cover)
}

fn play_icon_size(button_size: f32) -> f32 {
    if button_size >= 42.0 {
        18.0
    } else if button_size >= 32.0 {
        16.0
    } else {
        14.0
    }
}

fn cover_play_overlay(app: &mut App, ui: &mut Ui, th: &Theme, cover_rect: Rect, alpha: f32) -> bool {
    let bs = cover_play_button_size(cover_rect.width());
    let icon = play_icon_size(bs);
    circle_play(app, ui, th, cover_rect.center(), bs, icon, alpha)
}

/// Gio-style button (radius 8, secondary or accent). `label` is static UI
/// copy and is translated.
#[allow(clippy::too_many_arguments)]
fn go_button(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    rect: Rect,
    label: &str,
    icon: Option<&str>,
    accent: bool,
    text_size: f32,
    disabled: bool,
) -> bool {
    let label = i18n::t(label);
    let resp = ui.allocate_rect(
        rect,
        if disabled {
            Sense::hover()
        } else {
            Sense::click()
        },
    );
    let hovered = !disabled && (pointer_in(ui, rect) || resp.hovered());
    let hover_t = if disabled { 0.0 } else { theme::animate_hover(ui.ctx(), resp.id, hovered) };
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let pressed = resp.is_pointer_button_down_on();
    let painter = ui.painter().clone();
    let fg;
    if accent {
        let mut base = theme::lerp_color(th.accent, th.text, 0.10 * hover_t);
        if pressed { base = theme::lerp_color(base, th.base, 0.12); }
        if disabled {
            base = theme::with_alpha(base, 0x66);
        }
        theme::fill_rrect(&painter, rect, 8.0, base);
        fg = th.accent_fg;
    } else {
        let a = if disabled {
            0x0E
        } else {
            let a = 0x1B as f32 + (0x26 - 0x1B) as f32 * hover_t + if pressed { 0.08 } else { 0.0 };
            a.round().clamp(0.0, 255.0) as u8
        };
        theme::fill_rrect(&painter, rect, 8.0, theme::surface_alpha(th, a));
        theme::stroke_rrect(
            &painter,
            rect.shrink(0.5),
            8.0,
            1.0,
            theme::surface_alpha(th, 0x0C),
        );
        fg = if disabled { th.faint } else { th.text };
    }
    let font = widgets::font(text_size);
    let tw = if label.is_empty() {
        0.0
    } else {
        widgets::text_size(ui, label, font.clone()).x
    };
    let icon_size = 15.0;
    let gap = if icon.is_some() && !label.is_empty() {
        8.0
    } else {
        0.0
    };
    let total_w = if icon.is_some() { icon_size } else { 0.0 } + gap + tw;
    let start_x = rect.center().x - total_w * 0.5;
    if let Some(ic) = icon {
        let cx = start_x + icon_size * 0.5;
        widgets::paint_icon_centered(
            ui,
            &mut app.images,
            Rect::from_center_size(pos2(cx, rect.center().y), Vec2::splat(icon_size)),
            ic,
            icon_size,
            IconColor::Custom(fg),
        );
    }
    if !label.is_empty() {
        if icon.is_some() {
            let lx = start_x + icon_size + gap;
            draw_row_text(
                ui,
                Rect::from_min_size(pos2(lx, rect.top()), vec2(tw.max(1.0), rect.height())),
                label,
                text_size,
                fg,
                Align::Min,
                false,
                false,
            );
        } else {
            draw_row_text(ui, rect, label, text_size, fg, Align::Center, false, true);
        }
    }
    resp.clicked() && !disabled
}

fn button_flow(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    max_w: f32,
    btn_h: f32,
    items: &[FlowBtn<'_>],
) -> (f32, Option<usize>) {
    let mut placements: Vec<(usize, Pos2)> = Vec::new();
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    for (i, it) in items.iter().enumerate() {
        if x > 0.0 && x + it.w > max_w {
            x = 0.0;
            y += btn_h + 8.0;
        }
        placements.push((i, pos2(origin.x + x, origin.y + y)));
        x += it.w + 10.0;
    }
    let total_h = y + btn_h;
    let mut clicked = None;
    let bounding = Rect::from_min_size(origin, vec2(max_w.max(80.0), total_h.max(1.0)));
    abs_ui(ui, bounding, |ui| {
        for (i, pos) in placements {
            let it = &items[i];
            let rect = Rect::from_min_size(pos, vec2(it.w, btn_h));
            if go_button(app, ui, th, rect, it.label, it.icon, it.accent, 15.0, false) {
                clicked = Some(i);
            }
        }
    });
    (total_h, clicked)
}

fn action_buttons_flow(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    max_w: f32,
    btn_h: f32,
    items: &[(&str, Option<&str>, f32, bool)],
) -> (f32, Option<usize>) {
    let mut placements: Vec<(usize, Pos2)> = Vec::new();
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    let gap_x = 10.0;
    let gap_y = 8.0;
    for (i, it) in items.iter().enumerate() {
        let w = it.2;
        if x > 0.0 && x + w > max_w {
            x = 0.0;
            y += btn_h + gap_y;
        }
        placements.push((i, pos2(origin.x + x, origin.y + y)));
        x += w + gap_x;
    }
    let total_h = y + btn_h;
    let mut clicked = None;
    let bounding = Rect::from_min_size(origin, vec2(max_w.max(80.0), total_h.max(1.0)));
    abs_ui(ui, bounding, |ui| {
        for (i, pos) in placements {
            let it = &items[i];
            let rect = Rect::from_min_size(pos, vec2(it.2, btn_h));
            if go_button(app, ui, th, rect, it.0, it.1, it.3, 15.0, false) {
                clicked = Some(i);
            }
        }
    });
    (total_h, clicked)
}

/// Header with an inline action; title/subtitle/label are static UI copy.
fn header_with_action(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    title: &str,
    subtitle: &str,
    label: &str,
    icon: Option<&str>,
    action_w: f32,
    accent: bool,
) -> bool {
    let title = i18n::t(title);
    let subtitle = i18n::t(subtitle);
    let start = ui.cursor().min;
    let w = ui.available_width();
    let title_h = vavin_line_h(80.0);
    flow_text_top(ui, start.x, start.y, title, 80.0, true, th.text);
    let mut header_h = title_h + 6.0;
    let mut sub_y = start.y + title_h + 6.0;
    if !subtitle.is_empty() {
        let maxw = w.min(900.0).max(80.0);
        let lines = flow_text_wrap(ui, start.x, sub_y, subtitle, 15.0, false, th.text_dim, maxw);
        let sh = lines as f32 * body_line_h(15.0);
        header_h += sh;
        sub_y += sh;
    }
    let _ = sub_y;
    if label.is_empty() {
        ui.add_space(header_h);
        return false;
    }
    let h = 38.0;
    let (rect, total_h) = if w >= action_w + 300.0 {
        (
            Rect::from_min_size(
                pos2(start.x + w - action_w, start.y + 22.0),
                vec2(action_w, h),
            ),
            header_h.max(22.0 + h),
        )
    } else {
        (
            Rect::from_min_size(
                pos2(start.x, start.y + header_h + 8.0),
                vec2(action_w.min(w), h),
            ),
            header_h + 8.0 + h,
        )
    };
    let clicked = abs_ui(ui, rect, |ui| {
        go_button(app, ui, th, rect, label, icon, accent, 15.0, false)
    });
    ui.add_space(total_h);
    clicked
}

/// Static section heading (translated UI copy).
fn draw_section_title(ui: &mut Ui, th: &Theme, x: f32, y: f32, text: &str) -> f32 {
    flow_text_top(ui, x, y, i18n::t(text), 52.0, true, th.text);
    vavin_line_h(52.0)
}

/// Static page label heading (translated UI copy).
fn section_title(ui: &mut Ui, th: &Theme, text: &str, first: bool) {
    if !first {
        ui.add_space(18.0);
    }
    ui.label(theme::heading(i18n::t(text), 52.0, th.text));
    ui.add_space(6.0);
}

fn draw_pager(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    rect: Rect,
    page: usize,
    total_pages: usize,
    key: &str,
) -> Option<usize> {
    let total_pages = total_pages.max(1);
    let page = page.max(1).min(total_pages);
    let ox = rect.left();
    let oy = rect.top();
    let can_prev = page > 1;
    let can_next = page < total_pages;
    let mut go = None;
    let area = Rect::from_min_size(pos2(ox, oy), vec2(184.0, 34.0));
    let edit_id = egui::Id::new(("aura_pager_edit", key));
    let focused_at_start = ui.memory(|m| m.has_focus(edit_id));
    if app.ui.pager_key != key {
        app.ui.pager_key = key.to_string();
        app.ui.pager_edit = page.to_string();
        app.ui.pager_focus = false;
    }
    if !focused_at_start {
        app.ui.pager_edit = page.to_string();
    }
    let page_text = page.to_string();
    let pager_edit = &mut app.ui.pager_edit;
    let images = &mut app.images;
    let mut pager_focus = app.ui.pager_focus;
    abs_ui(ui, area, |ui| {
        let prev_rect = Rect::from_min_size(pos2(ox, oy), Vec2::splat(34.0));
        let prev_col = if can_prev { th.text_dim } else { th.faint };
        let prev = widgets::icon_button(
            ui,
            images,
            prev_rect,
            "chevron-left",
            15.0,
            IconColor::Custom(prev_col),
            th,
            None,
        );
        let box_rect = Rect::from_min_size(pos2(ox + 40.0, oy), vec2(52.0, 34.0));
        let (top, bot, border, hint_col) = if th.dark {
            (
                Color32::from_rgba_unmultiplied(0x18, 0x17, 0x1D, 0xE0),
                Color32::from_rgba_unmultiplied(0x10, 0x0F, 0x14, 0xE8),
                th.glass_edge,
                th.faint,
            )
        } else {
            (
                Color32::from_rgb(0xF2, 0xF2, 0xF5),
                Color32::from_rgb(0xE2, 0xE2, 0xE8),
                Color32::from_black_alpha(0x28),
                th.muted,
            )
        };
        theme::gradient_rrect(ui.painter(), box_rect, 9.0, top, bot);
        theme::stroke_rrect(ui.painter(), box_rect.shrink(0.5), 9.0, 1.0, border);
        let edit_rect = Rect::from_min_size(
            pos2(box_rect.left() + 4.0, box_rect.top() + 2.0),
            vec2(box_rect.width() - 8.0, box_rect.height() - 4.0),
        );
        let hint = if pager_edit.is_empty() {
            egui::RichText::new(page_text.clone()).color(hint_col)
        } else {
            egui::RichText::new("")
        };
        let te = egui::TextEdit::singleline(pager_edit)
            .id(edit_id)
            .frame(false)
            .font(widgets::font(13.0))
            .text_color(th.text)
            .hint_text(hint)
            .hint_text_font(widgets::font(13.0))
            .horizontal_align(Align::Center)
            .vertical_align(Align::Center)
            .desired_width(edit_rect.width())
            .margin(egui::Margin::symmetric(0, 0));
        let focused_before_edit = ui.memory(|m| m.has_focus(edit_id));
        let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let edit_resp = ui.put(edit_rect, te);
        if edit_resp.gained_focus() {
            // Go clears the editor when it gains focus so typing a page number
            // replaces the current number instead of appending to it.
            pager_edit.clear();
        }
        let edit_focused = edit_resp.has_focus();
        if edit_resp.clicked() {
            ui.memory_mut(|m| m.request_focus(edit_id));
        }
        if edit_resp.hovered() || edit_focused {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        if focused_before_edit && enter_pressed {
            if let Ok(parsed) = pager_edit.trim().parse::<usize>() {
                go = Some(parsed.clamp(1, total_pages));
            }
            *pager_edit = page_text.clone();
            ui.memory_mut(|m| m.surrender_focus(edit_id));
            pager_focus = false;
        } else {
            pager_focus = edit_focused;
        }
        let count_rect = Rect::from_min_size(pos2(ox + 103.0, oy), vec2(46.0, 34.0));
        widgets::paint_text(
            ui,
            count_rect,
            &format!("/ {}", total_pages),
            widgets::font(12.0),
            th.muted,
            Align2::CENTER_CENTER,
            false,
        );
        let next_rect = Rect::from_min_size(pos2(ox + 150.0, oy), Vec2::splat(34.0));
        let next_col = if can_next { th.text_dim } else { th.faint };
        let next = widgets::icon_button(
            ui,
            images,
            next_rect,
            "chevron-right",
            15.0,
            IconColor::Custom(next_col),
            th,
            None,
        );
        if prev.clicked() && can_prev {
            go = Some(page - 1);
        } else if next.clicked() && can_next {
            go = Some(page + 1);
        }
    });
    app.ui.pager_focus = pager_focus;
    go
}

fn draw_paged_header(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    left: f32,
    top: f32,
    w: f32,
    title: &str,
    subtitle: &str,
    page: usize,
    total_pages: usize,
) -> (f32, Option<usize>) {
    let pager_w = 230.0;
    let mut title_w = w - pager_w - 24.0;
    if title_w < 180.0 {
        title_w = 120.0f32.max(w);
    }
    let title = i18n::t(title);
    let title_h = vavin_line_h(80.0);
    draw_top_heading(
        ui,
        Rect::from_min_size(pos2(left, top), vec2(title_w.max(10.0), title_h)),
        title,
        80.0,
        th.text,
        Align::Min,
    );
    let mut y = title_h + 2.0;
    if !subtitle.is_empty() {
        let lines = flow_text_wrap(
            ui,
            left,
            top + y,
            subtitle,
            15.0,
            false,
            th.text_dim,
            title_w.max(10.0),
        );
        y += lines as f32 * body_line_h(15.0);
    }
    let pager_rect = Rect::from_min_size(pos2(left + w - pager_w, top + 20.0), vec2(184.0, 34.0));
    let go = draw_pager(app, ui, th, pager_rect, page, total_pages, title);
    (y.max(58.0), go)
}

/// Draws a page header. `title` is static UI copy and is translated;
/// `subtitle` is rendered verbatim because callers pass pre-localized text or
/// dynamic data such as the search query.
fn draw_page_header(
    ui: &Ui,
    x: f32,
    y: f32,
    w: f32,
    title: &str,
    subtitle: &str,
    th: &Theme,
) -> f32 {
    let title = i18n::t(title);
    let title_h = vavin_line_h(80.0);
    draw_top_heading(
        ui,
        Rect::from_min_size(pos2(x, y), vec2(w.max(10.0), title_h)),
        title,
        80.0,
        th.text,
        Align::Min,
    );
    let mut h = title_h + 6.0;
    if !subtitle.is_empty() {
        let maxw = w.min(900.0).max(80.0);
        let lines = flow_text_wrap(
            ui,
            x,
            y + title_h + 6.0,
            subtitle,
            15.0,
            false,
            th.text_dim,
            maxw,
        );
        h += lines as f32 * body_line_h(15.0);
    }
    h
}

fn page_scroll(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    top: f32,
    key: &str,
    add: impl FnOnce(&mut App, &mut Ui, f32),
) {
    let left = rect.left() + 34.0;
    let right = (rect.right() - 34.0).max(left + 80.0);
    let w = (right - left - 24.0).max(80.0);
    // Extend the ScrollArea's outer rect to the viewport edge so egui's
    // floating scroll bar sits flush right; content width stays `w`.
    let outer_rect = Rect::from_min_max(
        pos2(left, rect.top()),
        pos2(rect.right().max(left), rect.bottom()),
    );
    let jump = app.ui.scroll_to_top;
    let mut sa = egui::ScrollArea::vertical()
        .id_salt(("library-page", key))
        .auto_shrink([false, false]);
    if jump {
        sa = sa.vertical_scroll_offset(0.0);
    }
    abs_ui_clip_bleed(ui, outer_rect, |ui| {
        sa.show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let w = w.max(80.0);
            ui.set_width(w);
            ui.add_space(top);
            add(app, ui, w);
            ui.add_space(40.0);
        });
    });
    if jump {
        app.ui.scroll_to_top = false;
    }
}

fn page_scroll_core(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    top: f32,
    key: &str,
    add: impl FnOnce(&mut App, &mut Ui, Pos2, f32) -> f32,
) {
    let left = rect.left() + 34.0;
    let right = (rect.right() - 34.0).max(left + 80.0);
    let w = (right - left - 24.0).max(80.0);
    // Extend the ScrollArea's outer rect to the viewport edge so egui's
    // floating scroll bar sits flush right; content width stays `w`.
    let scroll_rect = Rect::from_min_max(
        pos2(left, rect.top()),
        pos2(rect.right().max(left), rect.bottom()),
    );
    let jump = app.ui.scroll_to_top;
    let mut sa = egui::ScrollArea::vertical()
        .id_salt(("library-page", key))
        .auto_shrink([false, false]);
    if jump {
        sa = sa.vertical_scroll_offset(0.0);
    }
    abs_ui_clip_bleed(ui, scroll_rect, |ui| {
        sa.show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(w.max(80.0));
            ui.add_space(top);
            let origin = pos2(left, ui.cursor().min.y);
            let h = add(app, ui, origin, w.max(80.0));
            ui.add_space(h.max(0.0) + 40.0);
        });
    });
    if jump {
        app.ui.scroll_to_top = false;
    }
}

fn paged_scroll(
    ui: &mut Ui,
    app: &mut App,
    rect: Rect,
    content_top: f32,
    key: &str,
    add: impl FnOnce(&mut App, &mut Ui, Pos2, f32) -> f32,
) {
    let left = rect.left() + 34.0;
    let right = (rect.right() - 34.0).max(left + 80.0);
    let w = (right - left - 24.0).max(80.0);
    let content_bottom = (rect.bottom() - 40.0).max(content_top + 1.0);
    // Extend the ScrollArea's outer rect to the viewport edge so egui's
    // floating scroll bar sits flush right; content width stays `w`.
    let scroll_rect = Rect::from_min_max(
        pos2(left, content_top),
        pos2(rect.right().max(left), content_bottom),
    );
    let jump = app.ui.scroll_to_top;
    let mut sa = egui::ScrollArea::vertical()
        .id_salt(("library-paged", key))
        .auto_shrink([false, false]);
    if jump {
        sa = sa.vertical_scroll_offset(0.0);
    }
    abs_ui_clip_bleed(ui, scroll_rect, |ui| {
        sa.show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ui.set_width(w.max(80.0));
            let origin = pos2(left, ui.cursor().min.y);
            let h = add(app, ui, origin, w.max(80.0));
            ui.add_space(h.max(0.0));
        });
    });
    if jump {
        app.ui.scroll_to_top = false;
    }
}

fn draw_pinned_back(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme) {
    let bs = 34.0;
    let br = Rect::from_min_size(pos2(rect.left() + 20.0, rect.top() + 18.0), Vec2::splat(bs));
    abs_ui(ui, br, |ui| {
        let resp = ui.allocate_rect(br, Sense::click());
        let hovered = pointer_in(ui, br) || resp.hovered();
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let ht = theme::animate_hover(ui.ctx(), resp.id, hovered);
        let alpha = (0x3A as f32 + (0x55 - 0x3A) as f32 * ht).round() as u8;
        let painter = ui.painter();
        painter.circle_filled(
            br.center(),
            bs * 0.5,
            Color32::from_rgba_unmultiplied(0x2C, 0x2C, 0x2F, alpha),
        );
        theme::stroke_rrect(
            painter,
            br.shrink(0.5),
            bs * 0.5,
            1.0,
            Color32::from_white_alpha(0x1A),
        );
        widgets::paint_icon_centered(
            ui,
            &mut app.images,
            br,
            "chevron-left",
            15.0,
            IconColor::Custom(th.text),
        );
        if resp.clicked() {
            app.back();
        }
    });
}

// ---------------------------------------------------------------------------
// Artist lines and metadata
// ---------------------------------------------------------------------------

fn artist_line(
    ui: &mut Ui,
    th: &Theme,
    rect: Rect,
    refs: &[ArtistRef],
    size: f32,
) -> Option<ArtistRef> {
    if rect.width() <= 4.0 || rect.height() <= 2.0 {
        return None;
    }
    let f = widgets::font(size);
    let mut x = rect.left();
    let right = rect.right();
    let mut clicked: Option<ArtistRef> = None;
    if refs.is_empty() {
        draw_row_text(
            ui,
            rect,
            i18n::t("Unknown artist"),
            size,
            th.text_dim,
            Align::Min,
            false,
            true,
        );
        return None;
    }
    let mut count = 0usize;
    for r in refs {
        let name = r.name.trim();
        if name.is_empty() {
            continue;
        }
        if count > 0 {
            let sep_w = widgets::text_size(ui, "; ", f.clone()).x;
            if x + sep_w > right {
                break;
            }
            let sep_rect = Rect::from_min_size(pos2(x, rect.top()), vec2(sep_w, rect.height()));
            draw_row_text(
                ui,
                sep_rect,
                "; ",
                size,
                th.text_dim,
                Align::Min,
                false,
                false,
            );
            x += sep_w;
        }
        count += 1;
        if x >= right - 2.0 {
            break;
        }
        let full_w = widgets::text_size(ui, name, f.clone()).x;
        let mut w = full_w;
        let mut truncated = false;
        if x + w > right {
            w = right - x;
            truncated = true;
        }
        if w <= 3.0 {
            break;
        }
        let seg = Rect::from_min_size(pos2(x, rect.top()), vec2(w, rect.height()));
        if !r.id.is_empty() {
            let resp = ui.allocate_rect(seg, Sense::click());
            let hovered = pointer_in(ui, seg) || resp.hovered();
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let ht = theme::animate_hover(ui.ctx(), resp.id, hovered);
            let col = theme::lerp_color(th.text_dim, th.accent, ht);
            draw_row_text(ui, seg, name, size, col, Align::Min, false, truncated);
            if resp.clicked() {
                clicked = Some(r.clone());
            }
        } else {
            draw_row_text(
                ui,
                seg,
                name,
                size,
                th.text_dim,
                Align::Min,
                false,
                truncated,
            );
        }
        x += w;
        if truncated {
            break;
        }
    }
    clicked
}

fn meta_line(
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    max_w: f32,
    refs: &[ArtistRef],
    rest: &str,
    size: f32,
) -> (f32, Option<ArtistRef>) {
    let f = widgets::font(size);
    let line_h = (size + 8.0).max(body_line_h(size) + 4.0);
    let max_w = max_w.max(80.0);
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    let mut clicked: Option<ArtistRef> = None;

    enum Seg {
        Text(String),
        Link(ArtistRef),
    }

    let mut segs: Vec<Seg> = Vec::new();
    let valid_refs: Vec<&ArtistRef> = refs.iter().filter(|r| !r.name.trim().is_empty()).collect();
    if valid_refs.is_empty() {
        if !rest.trim().is_empty() {
            segs.push(Seg::Text(rest.to_string()));
        }
    } else {
        for (i, r) in valid_refs.iter().enumerate() {
            if i > 0 {
                segs.push(Seg::Text("; ".to_string()));
            }
            segs.push(Seg::Link((*r).clone()));
        }
        if !rest.trim().is_empty() {
            segs.push(Seg::Text(format!(" · {}", rest)));
        }
    }

    for seg in segs {
        let text = match &seg {
            Seg::Text(t) => t.clone(),
            Seg::Link(r) => r.name.trim().to_string(),
        };
        if text.is_empty() {
            continue;
        }
        let mut w = widgets::text_size(ui, &text, f.clone()).x;
        if x > 0.0 && x + w > max_w {
            x = 0.0;
            y += line_h;
        }
        let mut truncated = false;
        if w > max_w {
            w = max_w;
            truncated = true;
        }
        let r = Rect::from_min_size(pos2(origin.x + x, origin.y + y), vec2(w, line_h));
        match seg {
            Seg::Link(a) => {
                if !a.id.is_empty() {
                    let resp = ui.allocate_rect(r, Sense::click());
                    let hovered = pointer_in(ui, r) || resp.hovered();
                    if hovered {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let ht = theme::animate_hover(ui.ctx(), resp.id, hovered);
                    let col = theme::lerp_color(th.text_dim, th.accent, ht);
                    draw_row_text(ui, r, &text, size, col, Align::Min, false, truncated);
                    if resp.clicked() {
                        clicked = Some(a);
                    }
                } else {
                    draw_row_text(
                        ui,
                        r,
                        &text,
                        size,
                        th.text_dim,
                        Align::Min,
                        false,
                        truncated,
                    );
                }
            }
            Seg::Text(_) => {
                draw_row_text(
                    ui,
                    r,
                    &text,
                    size,
                    th.text_dim,
                    Align::Min,
                    false,
                    truncated,
                );
            }
        }
        x += w;
    }
    (y + line_h, clicked)
}

// ---------------------------------------------------------------------------
// Cards and grids
// ---------------------------------------------------------------------------

fn grid_metrics(w: f32, min_cover: f32, max_cover: f32, gap: f32) -> (usize, f32) {
    let w = w.max(1.0);
    let mut min_c = min_cover;
    if min_c > w {
        min_c = 100.0f32.max(w);
    }
    let mut cols = (((w + gap) / (min_c + gap)).floor() as usize).max(1);
    let mut cover = ((w - gap * (cols as f32 - 1.0)) / cols as f32)
        .floor()
        .max(1.0);
    if cover > max_cover {
        cover = max_cover;
        cols = (((w + gap) / (cover + gap)).floor() as usize).max(1);
    }
    (cols, cover)
}

#[allow(clippy::too_many_arguments)]
fn album_card_in(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    rect: Rect,
    al: &Album,
    cover: f32,
    title_gap: f32,
    artist_gap: f32,
) {
    let parent = ui.allocate_rect(rect, Sense::click());
    let hovered = pointer_in(ui, rect);
    let hover_t = theme::animate_hover(ui.ctx(), parent.id, hovered);
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let cover_rect = Rect::from_min_size(rect.min, Vec2::splat(cover));
    theme::shadow_rrect(ui.painter(), cover_rect, 8.0, 4.0, 90);
    let title = if al.name.is_empty() {
        i18n::t("Unknown album")
    } else {
        al.name.as_str()
    };
    let cid = al.cover_id();
    widgets::paint_cover(
        ui,
        &mut app.images,
        cover_rect,
        title,
        &al.id,
        &cid,
        8.0,
        if hovered { 1.0 } else { 0.0 },
    );
    let mut nested_play = false;
    if hover_t > 0.01 {
        nested_play = cover_play_overlay(app, ui, th, cover_rect, hover_t);
    }
    let ty = rect.top() + cover + title_gap;
    draw_row_text(
        ui,
        Rect::from_min_size(pos2(rect.left(), ty), vec2(cover, 19.0)),
        title,
        15.0,
        th.text,
        Align::Min,
        false,
        true,
    );
    let artist_y = rect.top() + cover + artist_gap;
    let artist_rect = Rect::from_min_max(
        pos2(rect.left(), artist_y),
        pos2(
            rect.left() + cover,
            artist_y + (rect.height() - cover - artist_gap).max(20.0),
        ),
    );
    let refs = app.artist_refs_for_album(al);
    let artist_click = artist_line(ui, th, artist_rect, &refs, 14.0);
    if nested_play {
        if !al.id.is_empty() {
            app.play_album_id(&al.id);
        }
        return;
    }
    if let Some(a) = artist_click {
        app.open_artist(Artist {
            id: a.id,
            name: a.name,
            ..Default::default()
        });
        return;
    }
    if parent.secondary_clicked() {
        open_menu(app, ui, MenuTarget::Album(al.clone()), rect.center());
    } else if parent.clicked() && !al.id.is_empty() {
        app.open_album(al.clone());
    }
}

fn album_grid_at(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    albums: &[Album],
) -> f32 {
    if albums.is_empty() {
        return 0.0;
    }
    let gap = 22.0;
    let cs = app.cover_size();
    let (cols, cover) = grid_metrics(w, cs.grid_min(), cs.grid_max(), gap);
    let card_h = cover + 54.0;
    let rows = (albums.len() + cols - 1) / cols;
    let total_h = rows as f32 * card_h + rows.saturating_sub(1) as f32 * gap;
    let area = Rect::from_min_size(origin, vec2(w, total_h.max(1.0)));
    abs_ui(ui, area, |ui| {
        // Only paint cards intersecting the scroll viewport. Large artist
        // pages can contain hundreds of albums; requesting all off-screen
        // covers every frame thrashes the bounded texture cache (flicker).
        let clip = ui.clip_rect().expand2(vec2(0.0, 40.0));
        for (i, al) in albums.iter().enumerate() {
            let x = (i % cols) as f32 * (cover + gap);
            let y = (i / cols) as f32 * (card_h + gap);
            let rect = Rect::from_min_size(pos2(origin.x + x, origin.y + y), vec2(cover, card_h));
            if !rect.intersects(clip) {
                continue;
            }
            album_card_in(app, ui, th, rect, al, cover, 7.0, 27.0);
        }
    });
    total_h
}

fn album_grid(app: &mut App, ui: &mut Ui, th: &Theme, albums: &[Album]) {
    if albums.is_empty() {
        return;
    }
    let origin = ui.cursor().min;
    let w = ui.available_width();
    let h = album_grid_at(app, ui, th, origin, w, albums);
    ui.add_space(h);
}

fn artist_card_in(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    rect: Rect,
    ar: &Artist,
    cover: f32,
    card_h: f32,
) {
    let parent = ui.allocate_rect(rect, Sense::click());
    let hovered = pointer_in(ui, rect);
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let cover_rect = Rect::from_min_size(rect.min, Vec2::splat(cover));
    theme::shadow_rrect(ui.painter(), cover_rect, cover * 0.5, 3.0, 80);
    let title = if ar.name.is_empty() {
        i18n::t("Unknown artist")
    } else {
        ar.name.as_str()
    };
    let cid = ar.cover_art.as_str();
    widgets::paint_cover(
        ui,
        &mut app.images,
        cover_rect,
        title,
        &ar.id,
        cid,
        cover * 0.5,
        if hovered { 1.0 } else { 0.0 },
    );
    let ty = rect.top() + cover + 9.0;
    draw_top_text(
        ui,
        Rect::from_min_size(pos2(rect.left(), ty), vec2(cover, 19.0)),
        title,
        15.0,
        th.text,
        Align::Center,
        false,
        true,
    );
    let count_y = ty + 20.0;
    draw_top_text(
        ui,
        Rect::from_min_size(
            pos2(rect.left(), count_y),
            vec2(cover, (rect.top() + card_h - count_y).max(20.0)),
        ),
        &albums_label(ar.album_count.max(0) as usize),
        14.0,
        th.text_dim,
        Align::Center,
        false,
        true,
    );
    if parent.secondary_clicked() {
        open_menu(app, ui, MenuTarget::Artist(ar.clone()), rect.center());
    } else if parent.clicked() && !ar.id.is_empty() {
        app.open_artist(ar.clone());
    }
}

fn artist_grid_at(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    artists: &[Artist],
) -> f32 {
    if artists.is_empty() {
        return 0.0;
    }
    let gap = 22.0;
    let cs = app.cover_size();
    let (cols, cover) = grid_metrics(w, cs.grid_min(), cs.grid_max(), gap);
    let card_h = cover + 58.0;
    let rows = (artists.len() + cols - 1) / cols;
    let total_h = rows as f32 * card_h + rows.saturating_sub(1) as f32 * gap;
    let area = Rect::from_min_size(origin, vec2(w, total_h.max(1.0)));
    abs_ui(ui, area, |ui| {
        for (i, ar) in artists.iter().enumerate() {
            let x = (i % cols) as f32 * (cover + gap);
            let y = (i / cols) as f32 * (card_h + gap);
            let rect = Rect::from_min_size(pos2(origin.x + x, origin.y + y), vec2(cover, card_h));
            artist_card_in(app, ui, th, rect, ar, cover, card_h);
        }
    });
    total_h
}

fn artist_grid(app: &mut App, ui: &mut Ui, th: &Theme, artists: &[Artist]) {
    if artists.is_empty() {
        return;
    }
    let origin = ui.cursor().min;
    let w = ui.available_width();
    let h = artist_grid_at(app, ui, th, origin, w, artists);
    ui.add_space(h);
}

fn play_playlist_by_id(app: &mut App, id: &str) {
    if id.is_empty() {
        return;
    }
    let Some(client) = app.client.clone() else {
        return;
    };
    let pid = id.to_string();
    let tx = app.tx.clone();
    std::thread::spawn(move || {
        let result = client.get_playlist(&pid).map(|pw| AlbumWithSongs {
            album: Album {
                id: pid.clone(),
                name: pw.playlist.name,
                ..Default::default()
            },
            songs: pw.entries,
        });
        let _ = tx.send(crate::state::BackendMsg::PlayAlbumLoaded {
            id: pid,
            result,
            shuffle: false,
        });
    });
}

fn playlist_card_in(app: &mut App, ui: &mut Ui, th: &Theme, rect: Rect, pl: &Playlist, cover: f32) {
    let parent = ui.allocate_rect(rect, Sense::click());
    let hovered = pointer_in(ui, rect);
    let hover_t = theme::animate_hover(ui.ctx(), parent.id, hovered);
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let cover_rect = Rect::from_min_size(rect.min, Vec2::splat(cover));
    theme::shadow_rrect(ui.painter(), cover_rect, 8.0, 4.0, 90);
    let name = if pl.name.is_empty() {
        i18n::t("Playlist")
    } else {
        pl.name.as_str()
    };
    let cid = if pl.cover_art.is_empty() {
        pl.id.as_str()
    } else {
        pl.cover_art.as_str()
    };
    widgets::paint_cover(
        ui,
        &mut app.images,
        cover_rect,
        name,
        &pl.id,
        cid,
        8.0,
        if hovered { 1.0 } else { 0.0 },
    );
    let mut nested_play = false;
    if hover_t > 0.01 && pl.song_count > 0 {
        nested_play = cover_play_overlay(app, ui, th, cover_rect, hover_t);
    }
    let ty = rect.top() + cover + 7.0;
    draw_row_text(
        ui,
        Rect::from_min_size(pos2(rect.left(), ty), vec2(cover, 19.0)),
        name,
        15.0,
        th.text,
        Align::Min,
        false,
        true,
    );
    draw_row_text(
        ui,
        Rect::from_min_size(pos2(rect.left(), ty + 20.0), vec2(cover, 27.0)),
        &songs_label(pl.song_count.max(0) as usize),
        14.0,
        th.text_dim,
        Align::Min,
        false,
        true,
    );
    if nested_play {
        play_playlist_by_id(app, &pl.id);
        return;
    }
    if parent.clicked() && !pl.id.is_empty() {
        app.open_playlist(pl.id.clone());
    }
}

fn playlist_grid_at(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    playlists: &[Playlist],
) -> f32 {
    if playlists.is_empty() {
        return 0.0;
    }
    let gap = 22.0;
    let cs = app.cover_size();
    let (cols, cover) = grid_metrics(w, cs.grid_min(), cs.grid_max(), gap);
    let card_h = cover + 54.0;
    let rows = (playlists.len() + cols - 1) / cols;
    let total_h = rows as f32 * card_h + rows.saturating_sub(1) as f32 * gap;
    let area = Rect::from_min_size(origin, vec2(w, total_h.max(1.0)));
    abs_ui(ui, area, |ui| {
        for (i, pl) in playlists.iter().enumerate() {
            let x = (i % cols) as f32 * (cover + gap);
            let y = (i / cols) as f32 * (card_h + gap);
            let rect = Rect::from_min_size(pos2(origin.x + x, origin.y + y), vec2(cover, card_h));
            playlist_card_in(app, ui, th, rect, pl, cover);
        }
    });
    total_h
}

fn playlist_grid(app: &mut App, ui: &mut Ui, th: &Theme, playlists: &[Playlist]) {
    if playlists.is_empty() {
        return;
    }
    let origin = ui.cursor().min;
    let w = ui.available_width();
    let h = playlist_grid_at(app, ui, th, origin, w, playlists);
    ui.add_space(h);
}

// ---------------------------------------------------------------------------
// Home
// ---------------------------------------------------------------------------

fn home_wrapped_card(app: &mut App, ui: &mut Ui, th: &Theme, rect: Rect) -> bool {
    let resp = ui.allocate_rect(rect, Sense::click());
    let hovered = pointer_in(ui, rect);
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter().clone();
    let ht = theme::animate_hover(ui.ctx(), resp.id, hovered);
    theme::fill_rrect(&painter, rect, 14.0, theme::card_fill(th, ht));
    let cover = 64.0;
    let cover_rect = Rect::from_min_size(
        pos2(rect.left() + 14.0, rect.center().y - cover * 0.5),
        Vec2::splat(cover),
    );
    if let Some(tex) = app.images.embedded(ui.ctx(), "appicon/aurora_256.png") {
        // Clip the app icon to the tile shape with the featherable rounded-rect
        // primitive instead of drawing a dark square shadow behind the PNG's
        // transparent rounded corners (those corners showed up as grey horns
        // on the light theme).
        let corner = egui::CornerRadius::same(10);
        let shape = egui::epaint::RectShape::filled(cover_rect, corner, Color32::WHITE)
            .with_texture(tex, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
        painter
            .with_clip_rect(cover_rect.expand(1.0))
            .add(shape);
        theme::stroke_rrect(
            &painter,
            cover_rect.shrink(0.5),
            10.0,
            1.0,
            if th.dark {
                Color32::from_white_alpha(0x22)
            } else {
                Color32::from_black_alpha(0x18)
            },
        );
    } else {
        widgets::paint_cover(
            ui,
            &mut app.images,
            cover_rect,
            i18n::t("Wrapped"),
            "wrapped",
            "",
            10.0,
            0.0,
        );
    }
    let year = if app.wrapped.year > 0 {
        app.wrapped.year
    } else {
        current_year()
    };
    let tx = rect.left() + 14.0 + cover + 16.0;
    let title = i18n::tf("Your {} Wrapped", &[&year.to_string()]);
    draw_row_text(
        ui,
        Rect::from_min_max(
            pos2(tx, rect.top() + 20.0),
            pos2(rect.right() - 58.0, rect.top() + 48.0),
        ),
        &title,
        18.0,
        th.text,
        Align::Min,
        true,
        true,
    );
    draw_row_text(
        ui,
        Rect::from_min_max(
            pos2(tx, rect.top() + 48.0),
            pos2(rect.right() - 58.0, rect.top() + 72.0),
        ),
        i18n::t("Your top songs, artists & genres"),
        13.0,
        th.text_dim,
        Align::Min,
        false,
        true,
    );
    widgets::paint_icon_centered(
        ui,
        &mut app.images,
        Rect::from_min_size(
            pos2(rect.right() - 34.0, rect.top() + 35.5),
            Vec2::splat(15.0),
        ),
        "chevron-right",
        15.0,
        IconColor::Custom(th.text_dim),
    );
    resp.clicked()
}

fn quick_pick_card_in(app: &mut App, ui: &mut Ui, th: &Theme, rect: Rect, al: &Album) {
    let parent = ui.allocate_rect(rect, Sense::click());
    let hovered = pointer_in(ui, rect);
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter().clone();
    let ht = theme::animate_hover(ui.ctx(), parent.id, hovered);
    theme::fill_rrect(&painter, rect, 9.0, theme::card_fill(th, ht));
    let cover = 70.0f32.min(rect.height());
    let cover_rect = Rect::from_min_size(rect.min, Vec2::splat(cover));
    let title = if al.name.is_empty() {
        i18n::t("Unknown album")
    } else {
        al.name.as_str()
    };
    let cid = al.cover_id();
    widgets::paint_cover(
        ui,
        &mut app.images,
        cover_rect,
        title,
        &al.id,
        &cid,
        9.0,
        if hovered { 1.0 } else { 0.0 },
    );
    let mut nested_play = false;
    if ht > 0.01 {
        nested_play = cover_play_overlay(app, ui, th, cover_rect, ht);
    }
    let tx = rect.left() + cover + 14.0;
    let card_h = rect.height();
    draw_row_text(
        ui,
        Rect::from_min_max(
            pos2(tx, rect.top() + card_h * 0.5 - 15.0),
            pos2(rect.right() - 10.0, rect.top() + card_h * 0.5 + 1.0),
        ),
        title,
        14.0,
        th.text,
        Align::Min,
        true,
        true,
    );
    let artist_rect = Rect::from_min_max(
        pos2(tx, rect.top() + card_h * 0.5 + 2.0),
        pos2(rect.right() - 10.0, rect.top() + card_h * 0.5 + 19.0),
    );
    let refs = app.artist_refs_for_album(al);
    let artist_click = artist_line(ui, th, artist_rect, &refs, 13.0);
    if nested_play {
        if !al.id.is_empty() {
            app.play_album_id(&al.id);
        }
        return;
    }
    if let Some(a) = artist_click {
        app.open_artist(Artist {
            id: a.id,
            name: a.name,
            ..Default::default()
        });
        return;
    }
    if parent.secondary_clicked() {
        open_menu(app, ui, MenuTarget::Album(al.clone()), rect.center());
    } else if parent.clicked() && !al.id.is_empty() {
        app.open_album(al.clone());
    }
}

fn quick_picks_at(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    albums: &[Album],
) -> f32 {
    if albums.is_empty() {
        return 0.0;
    }
    let cols = if w < 520.0 { 2usize } else { 3usize };
    let gap = 14.0;
    let card_w = ((w - gap * (cols as f32 - 1.0)) / cols as f32)
        .floor()
        .max(1.0);
    let card_h = 70.0;
    let rows = (albums.len() + cols - 1) / cols;
    let total_h = rows as f32 * card_h + rows.saturating_sub(1) as f32 * gap;
    let area = Rect::from_min_size(origin, vec2(w, total_h.max(1.0)));
    abs_ui(ui, area, |ui| {
        for (i, al) in albums.iter().enumerate() {
            let x = (i % cols) as f32 * (card_w + gap);
            let y = (i / cols) as f32 * (card_h + gap);
            let rect = Rect::from_min_size(pos2(origin.x + x, origin.y + y), vec2(card_w, card_h));
            quick_pick_card_in(app, ui, th, rect, al);
        }
    });
    total_h
}

#[allow(clippy::too_many_arguments)]
/// Shelf header; `title` is static UI copy and is translated.
fn shelf_header(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    rect: Rect,
    title: &str,
    key: &str,
    scrollable: bool,
    can_prev: bool,
    can_next: bool,
    page: usize,
    total_pages: usize,
) -> ShelfAction {
    flow_text_top(ui, rect.left(), rect.top(), i18n::t(title), 52.0, true, th.text);
    let bs = 30.0;
    let top = rect.top() + 12.0;
    let mut right = rect.right();
    let mut action = ShelfAction::None;
    let area = Rect::from_min_size(pos2(rect.left(), rect.top()), vec2(rect.width(), 70.0));
    let _ = key;
    abs_ui(ui, area, |ui| {
        // refresh (rightmost)
        right -= bs;
        let refresh_rect = Rect::from_min_size(pos2(right, top), Vec2::splat(bs));
        let refresh = widgets::icon_button(
            ui,
            &mut app.images,
            refresh_rect,
            "repeat",
            15.0,
            IconColor::Custom(th.text_dim),
            th,
            None,
        );
        if refresh.clicked() {
            action = ShelfAction::Refresh;
        }
        right -= 4.0;
        if scrollable {
            right -= bs;
            let next_rect = Rect::from_min_size(pos2(right, top), Vec2::splat(bs));
            let next = widgets::icon_button(
                ui,
                &mut app.images,
                next_rect,
                "chevron-right",
                15.0,
                IconColor::Custom(if can_next { th.text_dim } else { th.faint }),
                th,
                None,
            );
            if next.clicked() && can_next {
                action = ShelfAction::Next;
            }
            right -= 4.0;
            right -= bs;
            let prev_rect = Rect::from_min_size(pos2(right, top), Vec2::splat(bs));
            let prev = widgets::icon_button(
                ui,
                &mut app.images,
                prev_rect,
                "chevron-left",
                15.0,
                IconColor::Custom(if can_prev { th.text_dim } else { th.faint }),
                th,
                None,
            );
            if prev.clicked() && can_prev {
                action = ShelfAction::Prev;
            }
            right -= 4.0;
            right -= 46.0;
            let label_rect = Rect::from_min_size(pos2(right, top), vec2(46.0, bs));
            draw_row_text(
                ui,
                label_rect,
                &format!("{} / {}", page + 1, total_pages),
                12.0,
                th.muted,
                Align::Max,
                false,
                false,
            );
        }
    });
    action
}

fn song_shelf_card_in(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    rect: Rect,
    songs: &[Song],
    idx: usize,
    cover: f32,
) {
    let song = &songs[idx];
    let parent = ui.allocate_rect(rect, Sense::click());
    let hovered = pointer_in(ui, rect);
    let hover_t = theme::animate_hover(ui.ctx(), parent.id, hovered);
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let cover_rect = Rect::from_min_size(rect.min, Vec2::splat(cover));
    theme::shadow_rrect(ui.painter(), cover_rect, 9.0, 4.0, 90);
    let title = if song.title.is_empty() {
        i18n::t("Unknown title")
    } else {
        song.title.as_str()
    };
    let ck = if !song.album_id.is_empty() {
        song.album_id.as_str()
    } else {
        song.id.as_str()
    };
    let cid = song.cover_id();
    widgets::paint_cover(
        ui,
        &mut app.images,
        cover_rect,
        title,
        ck,
        &cid,
        9.0,
        if hovered { 1.0 } else { 0.0 },
    );
    let mut nested_play = false;
    if hover_t > 0.01 && !song.id.is_empty() {
        nested_play = cover_play_overlay(app, ui, th, cover_rect, hover_t);
    }
    let ty = rect.top() + cover + 9.0;
    draw_row_text(
        ui,
        Rect::from_min_size(pos2(rect.left(), ty), vec2(cover, 19.0)),
        title,
        15.0,
        th.text,
        Align::Min,
        false,
        true,
    );
    let artist_y = ty + 20.0;
    let artist_rect = Rect::from_min_max(
        pos2(rect.left(), artist_y),
        pos2(
            rect.left() + cover,
            artist_y + (rect.height() - cover - 29.0).max(20.0),
        ),
    );
    let refs = app.song_artist_refs(song);
    let artist_click = artist_line(ui, th, artist_rect, &refs, 14.0);
    if nested_play {
        if !song.id.is_empty() {
            app.play_list(songs, idx, false);
        }
        return;
    }
    if let Some(a) = artist_click {
        app.open_artist(Artist {
            id: a.id,
            name: a.name,
            ..Default::default()
        });
        return;
    }
    if parent.secondary_clicked() {
        if !song.id.is_empty() {
            open_menu(app, ui, MenuTarget::Track(song.clone()), rect.center());
        }
    } else if parent.clicked() {
        app.open_song_album(song);
    }
}

fn shelf_edge_alpha(x: f32, row_rect: Rect, fade_w: f32, left_fade: bool, right_fade: bool) -> f32 {
    let mut alpha = 1.0_f32;
    if left_fade && x < row_rect.left() + fade_w {
        let t = ((x - row_rect.left()) / fade_w).clamp(0.0, 1.0);
        alpha = alpha.min(t * t * (3.0 - 2.0 * t));
    }
    if right_fade && x > row_rect.right() - fade_w {
        let t = ((row_rect.right() - x) / fade_w).clamp(0.0, 1.0);
        alpha = alpha.min(t * t * (3.0 - 2.0 * t));
    }
    alpha
}

/// Re-emits one recorded shelf-card shape with a true horizontal alpha mask.
/// Shapes in the opaque middle are added once; shapes crossing a fade zone are
/// split into thin vertical strips, each drawn with its interpolated alpha.
/// This makes the card itself transparent toward the edges instead of covering
/// it with a background-colored overlay.
fn emit_masked_shelf_shape(
    painter: &Painter,
    cs: &egui::epaint::ClippedShape,
    row_rect: Rect,
    fade_w: f32,
    left_fade: bool,
    right_fade: bool,
    stripe_w: f32,
) {
    let bounds = cs
        .shape
        .visual_bounding_rect()
        .intersect(cs.clip_rect)
        .intersect(Rect::from_min_max(
            pos2(row_rect.left(), row_rect.top() - 16.0),
            pos2(row_rect.right(), row_rect.bottom() + 16.0),
        ));
    let y0 = cs.clip_rect.top();
    let y1 = cs.clip_rect.bottom();
    if bounds.width() <= 0.05 || y1 <= y0 {
        return;
    }
    let left_end = row_rect.left() + fade_w;
    let right_start = row_rect.right() - fade_w;
    let mut cuts = vec![bounds.left(), bounds.right()];
    if left_fade && left_end > bounds.left() && left_end < bounds.right() {
        cuts.push(left_end);
    }
    if right_fade && right_start > bounds.left() && right_start < bounds.right() {
        cuts.push(right_start);
    }
    cuts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    cuts.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    let add = |x0: f32, x1: f32, opacity: f32| {
        if x1 <= x0 || opacity <= 0.003 {
            return;
        }
        let clip = cs.clip_rect.intersect(Rect::from_min_max(
            pos2(x0, y0),
            pos2(x1, y1),
        ));
        if clip.width() <= 0.01 || clip.height() <= 0.01 {
            return;
        }
        let mut p = painter.with_clip_rect(clip);
        if opacity < 0.997 {
            p.set_opacity(opacity);
        }
        p.add(cs.shape.clone());
    };
    for pair in cuts.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if b - a <= 0.01 {
            continue;
        }
        let mid = (a + b) * 0.5;
        let alpha = shelf_edge_alpha(mid, row_rect, fade_w, left_fade, right_fade);
        if alpha >= 0.997 {
            add(a, b, 1.0);
        } else if alpha > 0.003 {
            let mut x = a;
            while x < b - 0.001 {
                let xe = (x + stripe_w).min(b);
                let xm = (x + xe) * 0.5;
                let a_val = shelf_edge_alpha(xm, row_rect, fade_w, left_fade, right_fade);
                add(x, xe, a_val);
                x = xe;
            }
        }
    }
}

fn draw_shelf(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    title: &str,
    key: &str,
    data: &ShelfData<'_>,
) -> f32 {
    let cover = app.cover_size().shelf_dp();
    let gap = 22.0;
    let step = cover + gap;
    let total = data.len();
    let list_h = cover + 78.0;
    let card_h = list_h - 8.0;
    let per_page = (((w + gap) / step).floor() as usize).max(1);
    let total_pages = ((total + per_page - 1) / per_page).max(1);
    let content_w = total as f32 * cover + total.saturating_sub(1) as f32 * gap;
    let max_scroll = (content_w - w).max(0.0);
    let scrollable = max_scroll > 0.5;
    let page_stride = per_page as f32 * step;
    let now = ui.ctx().input(|i| i.time);

    let mut state = app
        .ui
        .home_shelf_scroll
        .get(key)
        .copied()
        .unwrap_or_default();
    state.offset = state.offset.clamp(0.0, max_scroll);
    state.target = state.target.clamp(0.0, max_scroll);
    state.anim_from = state.anim_from.clamp(0.0, max_scroll);
    let page = if scrollable && max_scroll > 0.0 && total_pages > 1 {
        (((state.target / max_scroll) * (total_pages - 1) as f32).round() as usize)
            .min(total_pages - 1)
    } else {
        0
    };
    let can_prev = scrollable && state.target > 0.5;
    let can_next = scrollable && state.target < max_scroll - 0.5;
    let head_rect = Rect::from_min_size(origin, vec2(w, 70.0));
    let action = shelf_header(
        app,
        ui,
        th,
        head_rect,
        title,
        key,
        scrollable,
        can_prev,
        can_next,
        page,
        total_pages,
    );
    if total == 0 {
        app.ui.home_shelf_scroll.insert(key.to_string(), state);
        return 70.0;
    }
    let mut new_target = state.target;
    match action {
        ShelfAction::Refresh => {
            app.refresh_home();
        }
        ShelfAction::Prev => {
            new_target = (state.target - page_stride).max(0.0);
        }
        ShelfAction::Next => {
            new_target = (state.target + page_stride).min(max_scroll);
        }
        ShelfAction::None => {}
    }
    if scrollable && (new_target - state.target).abs() > 0.01 {
        state.anim_from = state.offset;
        state.anim_start = now;
        state.anim_dur = 0.24;
        state.target = new_target;
        ui.ctx().request_repaint();
    }
    if (state.target - state.offset).abs() > 0.05 {
        let p = if state.anim_dur > 0.0 {
            ((now - state.anim_start) / state.anim_dur as f64).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let eased = 1.0 - (1.0 - p).powi(3);
        state.offset = state.anim_from + (state.target - state.anim_from) * eased as f32;
        if p >= 1.0 {
            state.offset = state.target;
        } else {
            ui.ctx().request_repaint();
        }
    } else {
        state.offset = state.target;
    }
    app.ui.home_shelf_scroll.insert(key.to_string(), state);

    let row_rect = Rect::from_min_size(
        pos2(origin.x, origin.y + 70.0),
        vec2(w, card_h.max(1.0)),
    );
    let clip = Rect::from_min_max(
        pos2(row_rect.left(), ui.clip_rect().top()),
        pos2(row_rect.right(), ui.clip_rect().bottom()),
    )
    .intersect(ui.clip_rect());
    if clip.width() > 0.5 && clip.height() > 0.5 {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(row_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        child.set_clip_rect(clip);
        child.spacing_mut().item_spacing = Vec2::ZERO;
        let first = ((state.offset / step).floor() as isize - 1).max(0) as usize;
        let last = (((state.offset + w) / step).ceil() as usize + 1).min(total);
        // Shelves page by whole cards, so the left card is never cut off by
        // scrolling; masking it would unnecessarily fade an aligned cover.
        let left_fade = false;
        let right_fade = scrollable && state.offset < max_scroll - 0.5;
        let fade_w = (cover * 0.30).clamp(36.0, 72.0).min(w * 0.45);
        let stripe_w = (3.0 / ui.ctx().pixels_per_point().max(1.0)).max(1.0);
        for i in first..last {
            let x = row_rect.left() + i as f32 * step - state.offset;
            if x + cover < row_rect.left() - 1.0 || x > row_rect.right() + 1.0 {
                continue;
            }
            let rect = Rect::from_min_size(pos2(x, row_rect.top()), vec2(cover, card_h));
            let crosses_fade = (left_fade && x < row_rect.left() + fade_w + 12.0)
                || (right_fade && x + cover > row_rect.right() - fade_w - 12.0);
            if crosses_fade {
                let ctx = child.ctx().clone();
                let layer = child.layer_id();
                let start = ctx.graphics_mut(|g| g.entry(layer).next_idx());
                match data {
                    ShelfData::Albums(albums) => {
                        album_card_in(app, &mut child, th, rect, &albums[i], cover, 9.0, 29.0);
                    }
                    ShelfData::Artists(artists) => {
                        artist_card_in(app, &mut child, th, rect, &artists[i], cover, card_h);
                    }
                    ShelfData::Songs(songs) => {
                        song_shelf_card_in(app, &mut child, th, rect, songs, i, cover);
                    }
                }
                let end = ctx.graphics_mut(|g| g.entry(layer).next_idx());
                if end.0 > start.0 {
                    let recorded: Vec<egui::epaint::ClippedShape> = ctx.graphics_mut(|g| {
                        let list = g.entry(layer);
                        let entries: Vec<egui::epaint::ClippedShape> = list
                            .all_entries()
                            .skip(start.0)
                            .take(end.0 - start.0)
                            .cloned()
                            .collect();
                        for idx in start.0..end.0 {
                            list.reset_shape(egui::layers::ShapeIdx(idx));
                        }
                        entries
                    });
                    let painter = child.painter().clone();
                    for cs in &recorded {
                        emit_masked_shelf_shape(
                            &painter,
                            cs,
                            row_rect,
                            fade_w,
                            left_fade,
                            right_fade,
                            stripe_w,
                        );
                    }
                }
            } else {
                match data {
                    ShelfData::Albums(albums) => {
                        album_card_in(app, &mut child, th, rect, &albums[i], cover, 9.0, 29.0);
                    }
                    ShelfData::Artists(artists) => {
                        artist_card_in(app, &mut child, th, rect, &artists[i], cover, card_h);
                    }
                    ShelfData::Songs(songs) => {
                        song_shelf_card_in(app, &mut child, th, rect, songs, i, cover);
                    }
                }
            }
        }
    }
    70.0 + list_h + 26.0
}

fn draw_home(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme, sc: f32) {
    let snap = home_snapshot(ui.ctx(), app);
    let wrapped_on_home = app.cfg.wrapped_show_on_home;
    page_scroll_core(ui, app, rect, 92.0 * sc, "home", |app, ui, origin, w| {
        let x = origin.x;
        let mut y = origin.y;
        let greeting = app.home_greeting();
        let stats = app.stats_line();
        let title_h = if greeting.is_empty() {
            0.0
        } else {
            vavin_line_h(90.0)
        };
        let stats_h = if stats.is_empty() {
            0.0
        } else {
            body_line_h(15.0)
        };
        let gap = if greeting.is_empty() { 0.0 } else { 2.0 };
        if !greeting.is_empty() {
            flow_text_top(ui, x, y, &greeting, 90.0, true, th.text);
        }
        let stats_y = y + title_h + gap;
        if !stats.is_empty() {
            flow_text_top(ui, x, stats_y, &stats, 15.0, false, th.text_dim);
        }
        y = stats_y + stats_h + 12.0 + 22.0;

        let empty_home = snap.newest.is_empty()
            && snap.recent.is_empty()
            && snap.frequent.is_empty()
            && snap.random.is_empty();
        if !app.home.loaded || (app.home.loading && empty_home) {
            if !snap.error.is_empty() && !app.home.loading {
                let retry = draw_error_banner(app, ui, th, pos2(x, y), w, &snap.error, "Try again");
                if retry {
                    app.load_home();
                }
                return y + 66.0 - origin.y;
            }
            let h = draw_empty_msg(ui, x, y, w, "Loading recently added albums...", th);
            return y + h - origin.y;
        }
        if !snap.error.is_empty() {
            let retry = draw_error_banner(app, ui, th, pos2(x, y), w, &snap.error, "Try again");
            if retry {
                app.load_home();
            }
            y += 66.0 + 20.0;
        }

        if wrapped_on_home {
            let card_rect = Rect::from_min_size(pos2(x, y), vec2(w, 86.0));
            let clicked = abs_ui(ui, card_rect, |ui| {
                home_wrapped_card(app, ui, th, card_rect)
            });
            if clicked {
                app.select_route(Route::Wrapped);
                app.ui.scroll_to_top = true;
            }
            y += 86.0 + 22.0;
        }

        let recent: &[Album] = if snap.recent.is_empty() {
            &snap.newest
        } else {
            &snap.recent
        };
        let recent = &recent[..recent.len().min(6)];
        let has_quick = !recent.is_empty();
        if has_quick {
            y += quick_picks_at(app, ui, th, pos2(x, y), w, recent);
            y += 34.0;
        }

        const DEFAULT_ORDER: [&str; 6] = [
            "favoriteArtists",
            "favoriteSongs",
            "recentlyAdded",
            "recentlyPlayed",
            "frequentlyPlayed",
            "randomAlbums",
        ];
        let order_len = if snap.order.is_empty() { DEFAULT_ORDER.len() } else { snap.order.len() };
        let mut added = 0usize;
        for oi in 0..order_len {
            let id: &str = if snap.order.is_empty() {
                DEFAULT_ORDER[oi]
            } else {
                snap.order[oi].as_str()
            };
            let shelf_opt: Option<(&str, &str, ShelfData<'_>)> = match id {
                "favoriteArtists" => {
                    if snap.fav_artists.is_empty() {
                        None
                    } else {
                        Some(("Favorite Artists", "home:favArtists", ShelfData::Artists(&snap.fav_artists)))
                    }
                }
                "favoriteSongs" => {
                    if snap.fav_songs.is_empty() {
                        None
                    } else {
                        Some(("Favorite Songs", "home:favSongs", ShelfData::Songs(&snap.fav_songs)))
                    }
                }
                "recentlyAdded" => {
                    if snap.newest.is_empty() {
                        None
                    } else {
                        Some(("Recently added", "home:newest", ShelfData::Albums(&snap.newest)))
                    }
                }
                "recentlyPlayed" => {
                    if snap.recent.is_empty() {
                        None
                    } else {
                        Some(("Recently played", "home:recent", ShelfData::Albums(&snap.recent)))
                    }
                }
                "frequentlyPlayed" => {
                    if snap.frequent.is_empty() {
                        None
                    } else {
                        Some(("Frequently played", "home:freq", ShelfData::Albums(&snap.frequent)))
                    }
                }
                "randomAlbums" => {
                    if snap.random.is_empty() {
                        None
                    } else {
                        Some(("Random Albums", "home:random", ShelfData::Albums(&snap.random)))
                    }
                }
                _ => None,
            };
            if let Some((title, key, data)) = shelf_opt {
                y += draw_shelf(app, ui, th, pos2(x, y), w, title, key, &data);
                added += 1;
            }
        }
        if !has_quick && added == 0 && !wrapped_on_home {
            y += draw_empty_msg(
                ui,
                x,
                y,
                w,
                "No albums found yet. Scan your library and they will show up here.",
                th,
            );
        }
        y - origin.y
    });
}

// ---------------------------------------------------------------------------
// Song tables
// ---------------------------------------------------------------------------

fn first_song_sort_dir(column: SongSortColumn) -> SongSortDir {
    match column {
        SongSortColumn::Rating => SongSortDir::Desc,
        SongSortColumn::Title
        | SongSortColumn::Album
        | SongSortColumn::Artist
        | SongSortColumn::Duration => SongSortDir::Asc,
    }
}

fn next_song_sort(current: Option<SongSort>, column: SongSortColumn) -> Option<SongSort> {
    match current {
        Some(sort) if sort.column == column => {
            if sort.dir == first_song_sort_dir(column) {
                Some(SongSort {
                    column,
                    dir: sort.dir.opposite(),
                })
            } else {
                None
            }
        }
        _ => Some(SongSort {
            column,
            dir: first_song_sort_dir(column),
        }),
    }
}

fn cmp_text_folded(a: &str, b: &str) -> std::cmp::Ordering {
    a.trim()
        .chars()
        .flat_map(char::to_lowercase)
        .cmp(b.trim().chars().flat_map(char::to_lowercase))
}

pub(crate) fn sort_songs(songs: &mut [Song], sort: SongSort, ratings: &std::collections::HashMap<String, i32>) {
    let order = |ord: std::cmp::Ordering| {
        if sort.dir == SongSortDir::Desc { ord.reverse() } else { ord }
    };
    match sort.column {
        SongSortColumn::Title => songs.sort_by(|a, b| order(cmp_text_folded(&a.title, &b.title))),
        SongSortColumn::Album => songs.sort_by(|a, b| order(cmp_text_folded(&a.album, &b.album))),
        SongSortColumn::Artist => songs.sort_by(|a, b| order(cmp_text_folded(&a.artist, &b.artist))),
        SongSortColumn::Rating => songs.sort_by(|a, b| {
            let ra = ratings.get(&a.id).copied().unwrap_or(a.user_rating);
            let rb = ratings.get(&b.id).copied().unwrap_or(b.user_rating);
            order(ra.cmp(&rb))
        }),
        SongSortColumn::Duration => songs.sort_by(|a, b| order(a.duration.cmp(&b.duration))),
    }
}

fn paint_sort_arrow(ui: &Ui, center: Pos2, dir: SongSortDir, color: Color32) {
    let r = 3.2;
    let (a, b, c) = if dir == SongSortDir::Asc {
        (
            pos2(center.x, center.y - r),
            pos2(center.x - r, center.y + r * 0.65),
            pos2(center.x + r, center.y + r * 0.65),
        )
    } else {
        (
            pos2(center.x, center.y + r),
            pos2(center.x - r, center.y - r * 0.65),
            pos2(center.x + r, center.y - r * 0.65),
        )
    };
    ui.painter()
        .add(egui::Shape::convex_polygon(vec![a, b, c], color, Stroke::NONE));
}

/// Song table sort header; `label` is static UI copy and is translated.
fn draw_sortable_header(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    rect: Rect,
    label: &str,
    sort_key: &str,
    column: SongSortColumn,
    align: Align,
) {
    let label = i18n::t(label);
    let resp = ui.interact(
        rect,
        ui.make_persistent_id(("track_sort_header", sort_key, column.key())),
        Sense::click(),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let current = app.ui.song_sort.get(sort_key).copied();
    if resp.clicked() {
        match next_song_sort(current, column) {
            Some(next) => {
                app.ui.song_sort.insert(sort_key.to_string(), next);
            }
            None => {
                app.ui.song_sort.remove(sort_key);
            }
        }
    }
    let active = current.filter(|s| s.column == column);
    let hover_t = theme::animate_hover(ui.ctx(), resp.id, resp.hovered());
    let color = if active.is_some() {
        th.text
    } else {
        theme::lerp_color(th.text_dim, th.text, hover_t)
    };
    let text_w = widgets::text_size(ui, label, widgets::font(13.0)).x;
    match align {
        Align::Max => {
            let label_rect = if active.is_some() {
                Rect::from_min_max(
                    rect.min,
                    pos2((rect.max.x - 12.0).max(rect.min.x + 1.0), rect.max.y),
                )
            } else {
                rect
            };
            draw_row_text(ui, label_rect, label, 13.0, color, Align::Max, false, false);
            if let Some(sort) = active {
                paint_sort_arrow(ui, pos2(rect.right() - 5.0, rect.center().y), sort.dir, color);
            }
        }
        _ => {
            draw_row_text(ui, rect, label, 13.0, color, Align::Min, false, false);
            if let Some(sort) = active {
                paint_sort_arrow(
                    ui,
                    pos2(rect.left() + text_w + 7.0, rect.center().y),
                    sort.dir,
                    color,
                );
            }
        }
    }
}

pub(crate) fn draw_track_head_at(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    show_number: bool,
    trailing: f32,
    sort_key: &str,
) {
    let h = 38.0;
    let (album_x, artist_x, rating_x, time_x) = track_columns_trailing(w, trailing);
    let painter = ui.painter();
    painter.rect_filled(
        Rect::from_min_size(origin, vec2(w, 1.0)),
        0.0,
        theme::surface_alpha(th, 0x14),
    );
    painter.rect_filled(
        Rect::from_min_size(pos2(origin.x, origin.y + h - 1.0), vec2(w, 1.0)),
        0.0,
        theme::surface_alpha(th, 0x14),
    );
    if show_number {
        draw_row_text(
            ui,
            Rect::from_min_size(pos2(origin.x + 24.0, origin.y), vec2(30.0, h)),
            "#",
            13.0,
            th.text_dim,
            Align::Min,
            true,
            false,
        );
    }
    draw_sortable_header(
        app,
        ui,
        th,
        Rect::from_min_size(
            pos2(origin.x + 60.0, origin.y),
            vec2((album_x - 60.0).max(10.0), h),
        ),
        "Title",
        sort_key,
        SongSortColumn::Title,
        Align::Min,
    );
    draw_sortable_header(
        app,
        ui,
        th,
        Rect::from_min_size(
            pos2(origin.x + album_x, origin.y),
            vec2((artist_x - album_x).max(10.0), h),
        ),
        "Album",
        sort_key,
        SongSortColumn::Album,
        Align::Min,
    );
    draw_sortable_header(
        app,
        ui,
        th,
        Rect::from_min_size(
            pos2(origin.x + artist_x, origin.y),
            vec2((rating_x - artist_x).max(10.0), h),
        ),
        "Artist",
        sort_key,
        SongSortColumn::Artist,
        Align::Min,
    );
    draw_sortable_header(
        app,
        ui,
        th,
        Rect::from_min_size(
            pos2(origin.x + rating_x, origin.y),
            vec2((time_x - rating_x).max(10.0), h),
        ),
        "Rating",
        sort_key,
        SongSortColumn::Rating,
        Align::Min,
    );
    let time_right = if trailing > 0.0 && w - trailing >= time_x {
        w - trailing
    } else {
        w
    };
    draw_sortable_header(
        app,
        ui,
        th,
        Rect::from_min_size(
            pos2(origin.x + time_x, origin.y),
            vec2((time_right - time_x).max(10.0), h),
        ),
        "Time",
        sort_key,
        SongSortColumn::Duration,
        Align::Max,
    );
}

fn song_is_downloaded(app: &App, song: &Song) -> bool {
    if song.id.is_empty() {
        return false;
    }
    if app.downloaded_path_for_song(&song.id).is_some() {
        return true;
    }
    app.downloads.iter().any(|j| {
        j.song_id == song.id
            && (j.status == "done" || j.status == "completed" || j.status == "complete")
    })
}

#[allow(clippy::too_many_arguments)]
fn draw_song_row_at(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    songs: &[Song],
    idx: usize,
    number: i32,
    use_track_numbers: bool,
    with_row_play: bool,
    on_play_opens_album: bool,
) {
    let song = &songs[idx];
    let rect = Rect::from_min_size(origin, vec2(w, 40.0));
    let row = ui.allocate_rect(rect, Sense::click());
    let hovered = pointer_in(ui, rect);
    let row_hover_t = theme::animate_hover(ui.ctx(), row.id, hovered);
    let current = app
        .current_song
        .as_ref()
        .map(|c| c.id == song.id && !song.id.is_empty())
        .unwrap_or(false);
    let starred = app.is_song_starred(song);
    let rating = app
        .ratings
        .get(&song.id)
        .copied()
        .unwrap_or(song.user_rating);
    let refs = app.song_artist_refs(song);
    let downloaded = song_is_downloaded(app, song);
    let painter = ui.painter().clone();
    if row_hover_t > 0.001 {
        theme::fill_rrect(&painter, rect, 6.0, theme::hover_alpha(th, (0x0C as f32 * row_hover_t).round() as u8));
    }
    painter.rect_filled(
        Rect::from_min_max(
            pos2(rect.left(), rect.bottom() - 1.0),
            pos2(rect.right(), rect.bottom()),
        ),
        0.0,
        theme::surface_alpha(th, 0x08),
    );

    let play_btn_size = if with_row_play {
        track_play_button_size(40.0)
    } else {
        0.0
    };
    let trailing = if with_row_play {
        play_btn_size + 22.0
    } else {
        0.0
    };
    let (album_x, artist_x, rating_x, time_x) = track_columns_trailing(w, trailing);

    // Heart (20x20 centered vertically at row start)
    let heart_box = Rect::from_min_size(pos2(origin.x, rect.center().y - 10.0), Vec2::splat(20.0));
    let heart_resp = ui.allocate_rect(heart_box, Sense::click());
    let heart_hovered = pointer_in(ui, heart_box) || heart_resp.hovered();
    let heart_t = theme::animate_hover(ui.ctx(), heart_resp.id, heart_hovered);
    if heart_hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if heart_t > 0.001 {
        theme::fill_rrect(&painter, heart_box, 10.0, theme::hover_alpha(th, (0x14 as f32 * heart_t).round() as u8));
    }
    let mut heart_col = if starred { th.accent } else { th.text_dim };
    if song.id.is_empty() {
        heart_col = theme::with_alpha(heart_col, 0x55);
    }
    let heart_icon_rect = Rect::from_center_size(heart_box.center(), Vec2::splat(14.0));
    if starred {
        paint_heart_filled(&painter, heart_icon_rect, heart_col);
    } else {
        widgets::paint_icon_centered(
            ui,
            &mut app.images,
            heart_box,
            "heart",
            14.0,
            IconColor::Custom(heart_col),
        );
    }

    let title = if song.title.is_empty() {
        i18n::t("Unknown title")
    } else {
        song.title.as_str()
    };
    if !use_track_numbers {
        let cover_size = 27.0;
        let cx = origin.x + 24.0;
        if current {
            widgets::paint_icon_centered(
                ui,
                &mut app.images,
                Rect::from_min_size(pos2(cx, rect.top()), vec2(cover_size, 40.0)),
                "volume",
                13.0,
                IconColor::Custom(th.accent),
            );
        } else {
            let cover_rect = Rect::from_min_size(
                pos2(cx, rect.center().y - cover_size * 0.5),
                Vec2::splat(cover_size),
            );
            let ck = if !song.album_id.is_empty() {
                song.album_id.as_str()
            } else {
                song.id.as_str()
            };
            let cid = song.cover_id();
            widgets::paint_cover(ui, &mut app.images, cover_rect, title, ck, &cid, 3.0, row_hover_t);
        }
    } else {
        let num_rect = Rect::from_min_size(pos2(origin.x + 24.0, rect.top()), vec2(30.0, 40.0));
        if current {
            widgets::paint_icon_centered(
                ui,
                &mut app.images,
                num_rect,
                "volume",
                12.0,
                IconColor::Custom(th.accent),
            );
        } else {
            draw_row_text(
                ui,
                num_rect,
                &format!("{}", number),
                13.0,
                th.text_dim,
                Align::Min,
                false,
                false,
            );
        }
    }

    // Title
    let title_left = origin.x + 60.0;
    let title_right = (origin.x + album_x - 12.0)
        .max(title_left + 40.0)
        .min(origin.x + w - 4.0);
    let title_col = if current { th.accent } else { th.text };
    draw_row_text(
        ui,
        Rect::from_min_max(
            pos2(title_left, rect.top()),
            pos2(title_right, rect.bottom()),
        ),
        title,
        15.0,
        title_col,
        Align::Min,
        false,
        true,
    );

    // Album link
    let album_clicked = if !song.album.trim().is_empty() {
        let album_rect = Rect::from_min_max(
            pos2(origin.x + album_x, rect.top()),
            pos2(
                (origin.x + artist_x - 8.0).max(origin.x + album_x + 20.0),
                rect.bottom(),
            ),
        );
        draw_album_link(ui, th, album_rect, &song.album)
    } else {
        false
    };

    // Artist links
    let artist_rect = Rect::from_min_max(
        pos2(origin.x + artist_x, rect.top()),
        pos2(
            (origin.x + rating_x - 8.0).max(origin.x + artist_x + 40.0),
            rect.bottom(),
        ),
    );
    let artist_click = if artist_rect.width() > 10.0 {
        artist_line(ui, th, artist_rect, &refs, 14.0)
    } else {
        None
    };

    // Rating stars
    let rating_rect = Rect::from_min_size(pos2(origin.x + rating_x, rect.top()), vec2(84.0, 40.0));
    let mut rating_clicked_pos: Option<Pos2> = None;
    if rating_rect.width() > 20.0 {
        let rresp = ui.allocate_rect(rating_rect, Sense::click());
        let star_step = 16.0f32;
        for s in 1..=5 {
            let cx = rating_rect.left() + star_step * (s as f32 - 1.0) + star_step * 0.5;
            let cy = rating_rect.center().y;
            if s <= rating {
                paint_star(&painter, pos2(cx, cy), 5.0, th.accent);
            } else if row_hover_t > 0.001 {
                paint_star(&painter, pos2(cx, cy), 5.0, theme::surface_alpha(th, (0x55 as f32 * row_hover_t).round() as u8));
            }
        }
        if rresp.clicked() {
            rating_clicked_pos = ui
                .ctx()
                .pointer_interact_pos()
                .or_else(|| ui.ctx().pointer_hover_pos());
        }
    }

    // Downloaded badge at start of duration column
    if downloaded {
        widgets::paint_icon_centered(
            ui,
            &mut app.images,
            Rect::from_min_size(pos2(origin.x + time_x, rect.top()), vec2(16.0, 40.0)),
            "download",
            13.0,
            IconColor::Custom(th.accent),
        );
    }

    // Duration
    let duration_right = if trailing > 0.0 && w - trailing >= time_x {
        origin.x + w - trailing
    } else {
        origin.x + w
    };
    draw_row_text(
        ui,
        Rect::from_min_max(
            pos2(origin.x + time_x, rect.top()),
            pos2(duration_right, rect.bottom()),
        ),
        &format_duration(song.duration as i64),
        13.0,
        th.text_dim,
        Align::Max,
        false,
        false,
    );

    // Row play button (search results)
    let mut play_clicked = false;
    if with_row_play && play_btn_size > 0.0 {
        let margin = 6.0;
        let btn_center = pos2(origin.x + w - margin - play_btn_size * 0.5, rect.center().y);
        play_clicked = circle_play(
            app,
            ui,
            th,
            btn_center,
            play_btn_size,
            play_icon_size(play_btn_size),
            1.0,
        );
    }

    let mut nested = false;
    if heart_resp.clicked() {
        nested = true;
        if !song.id.is_empty() {
            app.toggle_favorite(song);
        }
    }
    if album_clicked {
        nested = true;
        app.open_album_for_song(song);
    }
    if let Some(a) = artist_click {
        nested = true;
        app.open_artist(Artist {
            id: a.id,
            name: a.name,
            ..Default::default()
        });
    }
    if let Some(pos) = rating_clicked_pos {
        nested = true;
        if !song.id.is_empty() {
            let idxr = (((pos.x - rating_rect.left()) / 16.0).floor() as i32) + 1;
            let idxr = idxr.clamp(1, 5);
            let new_rating = if idxr == rating { 0 } else { idxr };
            app.set_rating(song, new_rating);
        }
    }
    if play_clicked {
        nested = true;
        if with_row_play {
            app.play_list(songs, idx, false);
        }
    }
    if nested {
        return;
    }
    if row.secondary_clicked() {
        if !song.id.is_empty() {
            open_menu(app, ui, MenuTarget::Track(song.clone()), rect.center());
        }
    } else if row.clicked() {
        if on_play_opens_album {
            app.open_song_album(song);
        } else {
            app.play_list(songs, idx, false);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn song_table_block(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    songs: &[Song],
    show_track_numbers: bool,
    with_row_play: bool,
    on_play_opens_album: bool,
    sort_key: &str,
) -> f32 {
    let mut sorted_storage: Option<Vec<Song>> = None;
    let mut sorted_arc: Option<std::sync::Arc<Vec<Song>>> = None;
    let songs: &[Song] = if let Some(sort) = app.ui.song_sort.get(sort_key).copied() {
        if songs.len() >= 96 {
            sorted_arc = Some(app.sorted_songs_view(sort_key, sort, songs));
            sorted_arc.as_deref().map(Vec::as_slice).unwrap_or(&[])
        } else {
            let mut sorted = songs.to_vec();
            sort_songs(&mut sorted, sort, &app.ratings);
            sorted_storage = Some(sorted);
            sorted_storage.as_deref().unwrap_or(&[])
        }
    } else {
        songs
    };
    let row_h = 40.0;
    let total_h = 38.0 + songs.len() as f32 * row_h;
    let area = Rect::from_min_size(origin, vec2(w, total_h.max(38.0)));
    let viewport_top = ui.clip_rect().top() + ui.visuals().clip_rect_margin;
    let sticky_header = origin.y < viewport_top - 0.5
        && origin.y + total_h > viewport_top + 38.0;
    abs_ui(ui, area, |ui| {
        let trailing = if with_row_play {
            track_play_button_size(row_h) + 22.0
        } else {
            0.0
        };
        let original_clip = ui.clip_rect();
        if sticky_header {
            // Clip the scrolling rows below the pinned header so they vanish
            // cleanly at its lower edge instead of showing through a backdrop.
            let rows_top = viewport_top + 38.0;
            let clipped = Rect::from_min_max(
                Pos2::new(original_clip.left(), original_clip.top().max(rows_top)),
                original_clip.max,
            );
            ui.set_clip_rect(clipped);
        } else {
            draw_track_head_at(
                app,
                ui,
                th,
                origin,
                w,
                show_track_numbers,
                trailing,
                sort_key,
            );
        }
        // Cull rows outside the scroll viewport. Besides avoiding wasted text
        // work this prevents hundreds of off-screen cover requests from
        // evicting the covers currently visible on large artist pages.
        let rows_top = origin.y + 38.0;
        let clip = ui.clip_rect().expand2(vec2(0.0, row_h));
        let first = (((clip.top() - rows_top) / row_h).floor() as i64)
            .clamp(0, songs.len() as i64) as usize;
        let end = (((clip.bottom() - rows_top) / row_h).ceil() as i64)
            .clamp(0, songs.len() as i64) as usize;
        for i in first..end {
            let y = rows_top + i as f32 * row_h;
            let num = if show_track_numbers && songs[i].track > 0 {
                songs[i].track
            } else {
                (i + 1) as i32
            };
            draw_song_row_at(
                app,
                ui,
                th,
                pos2(origin.x, y),
                w,
                songs,
                i,
                num,
                show_track_numbers,
                with_row_play,
                on_play_opens_album,
            );
        }
        if sticky_header {
            ui.set_clip_rect(original_clip);
            // Keep the sortable column header visible while the table scrolls
            // underneath it, pinned to the top of the scroll viewport.
            let header_origin = pos2(origin.x, viewport_top);
            draw_track_head_at(
                app,
                ui,
                th,
                header_origin,
                w,
                show_track_numbers,
                trailing,
                sort_key,
            );
        }
    });
    total_h
}

fn song_table_inline(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    songs: &[Song],
    use_track_numbers: bool,
) {
    let origin = ui.cursor().min;
    let w = ui.available_width();
    let h = song_table_block(
        app,
        ui,
        th,
        origin,
        w,
        songs,
        use_track_numbers,
        false,
        false,
        "inline",
    );
    ui.add_space(h);
}

fn draw_songs(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme, sc: f32) {
    let left = rect.left() + 34.0;
    let right = (rect.right() - 34.0).max(left + 80.0);
    let full_w = right - left;
    let top = rect.top() + 92.0 * sc;
    let loading = !app.songs_loaded && app.prefetch_started;
    if loading {
        let _ = draw_page_header(ui, left, top, full_w, "Songs", i18n::t("Loading songs..."), th);
        let key = "songs:loading";
        let content_top = top + vavin_line_h(80.0) + 6.0 + body_line_h(15.0) + 4.0;
        paged_scroll(ui, app, rect, content_top, key, |_app, _ui, _origin, _w| {
            0.0
        });
        return;
    }
    let all_len = app.library_songs.len();
    let total_pages = ((all_len + SONGS_PAGE_SIZE - 1) / SONGS_PAGE_SIZE).max(1);
    let mut cur = app.ui.page_songs.max(1).min(total_pages);
    app.ui.page_songs = cur;
    let subtitle = songs_label(all_len);
    let (header_h, go) = draw_paged_header(
        app,
        ui,
        th,
        left,
        top,
        full_w,
        "Songs",
        &subtitle,
        cur,
        total_pages,
    );
    if let Some(p) = go {
        cur = p.max(1).min(total_pages);
        app.ui.page_songs = cur;
        app.ui.scroll_to_top = true;
    }
    let start = (cur - 1) * SONGS_PAGE_SIZE;
    let end = (start + SONGS_PAGE_SIZE).min(all_len);
    let slice: Vec<Song> = if start < all_len {
        if let Some(sort) = app.ui.song_sort.get("songs").copied() {
            app.sorted_library_page(sort, start, end)
        } else {
            app.library_songs[start..end].to_vec()
        }
    } else {
        Vec::new()
    };
    let content_top = top + header_h + 4.0;
    let key = format!("songs:{}", cur);
    paged_scroll(ui, app, rect, content_top, &key, |app, ui, origin, w| {
        if loading || slice.is_empty() {
            let msg = if all_len == 0 {
                "No songs found."
            } else {
                "No songs on this page."
            };
            return draw_empty_msg(ui, origin.x, origin.y, w, msg, th);
        }
        song_table_block(app, ui, th, origin, w, &slice, false, false, false, "songs")
    });
}

fn draw_albums(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme, sc: f32) {
    let left = rect.left() + 34.0;
    let right = (rect.right() - 34.0).max(left + 80.0);
    let full_w = right - left;
    let top = rect.top() + 92.0 * sc;
    let loading = !app.albums_loaded && app.prefetch_started;
    if loading {
        let h = draw_page_header(ui, left, top, full_w, "Albums", i18n::t("Loading albums..."), th);
        let content_top = top + h + 4.0;
        paged_scroll(
            ui,
            app,
            rect,
            content_top,
            "albums:loading",
            |_app, _ui, _origin, _w| 0.0,
        );
        return;
    }
    let total = app.library_albums.len();
    let total_pages = ((total + ALBUMS_PAGE_SIZE - 1) / ALBUMS_PAGE_SIZE).max(1);
    let mut cur = app.ui.page_albums.max(1).min(total_pages);
    app.ui.page_albums = cur;
    let subtitle = albums_label(total);
    let (header_h, go) = draw_paged_header(
        app,
        ui,
        th,
        left,
        top,
        full_w,
        "Albums",
        &subtitle,
        cur,
        total_pages,
    );
    if let Some(p) = go {
        cur = p.max(1).min(total_pages);
        app.ui.page_albums = cur;
        app.ui.scroll_to_top = true;
    }
    let start = (cur - 1) * ALBUMS_PAGE_SIZE;
    let end = (start + ALBUMS_PAGE_SIZE).min(total);
    let slice: Vec<Album> = if start < total {
        app.library_albums[start..end].to_vec()
    } else {
        Vec::new()
    };
    let content_top = top + header_h + 4.0;
    let key = format!("albums:{}", cur);
    paged_scroll(ui, app, rect, content_top, &key, |app, ui, origin, w| {
        if slice.is_empty() {
            return draw_empty_msg(
                ui,
                origin.x,
                origin.y,
                w,
                "No albums found yet. Scan your library and they will show up here.",
                th,
            );
        }
        album_grid_at(app, ui, th, origin, w, &slice)
    });
}

fn draw_artists(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme, sc: f32) {
    let left = rect.left() + 34.0;
    let right = (rect.right() - 34.0).max(left + 80.0);
    let full_w = right - left;
    let top = rect.top() + 92.0 * sc;
    let loading = !app.artists_loaded && app.prefetch_started;
    if loading {
        let h = draw_page_header(ui, left, top, full_w, "Artists", i18n::t("Loading artists..."), th);
        let content_top = top + h + 4.0;
        paged_scroll(
            ui,
            app,
            rect,
            content_top,
            "artists:loading",
            |_app, _ui, _origin, _w| 0.0,
        );
        return;
    }
    let total = app.library_artists.len();
    let total_pages = ((total + ARTISTS_PAGE_SIZE - 1) / ARTISTS_PAGE_SIZE).max(1);
    let mut cur = app.ui.page_artists.max(1).min(total_pages);
    app.ui.page_artists = cur;
    let subtitle = "";
    let (header_h, go) = draw_paged_header(
        app,
        ui,
        th,
        left,
        top,
        full_w,
        "Artists",
        subtitle,
        cur,
        total_pages,
    );
    if let Some(p) = go {
        cur = p.max(1).min(total_pages);
        app.ui.page_artists = cur;
        app.ui.scroll_to_top = true;
    }
    let start = (cur - 1) * ARTISTS_PAGE_SIZE;
    let end = (start + ARTISTS_PAGE_SIZE).min(total);
    let slice: Vec<Artist> = if start < total {
        app.library_artists[start..end].to_vec()
    } else {
        Vec::new()
    };
    let content_top = top + header_h + 4.0;
    let key = format!("artists:{}", cur);
    paged_scroll(ui, app, rect, content_top, &key, |app, ui, origin, w| {
        if slice.is_empty() {
            return draw_empty_msg(ui, origin.x, origin.y, w, "No artists found.", th);
        }
        artist_grid_at(app, ui, th, origin, w, &slice)
    });
}

fn draw_favorite_artist_rows(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    artists: &[Artist],
) -> f32 {
    let row_h = 36.0;
    let total_h = artists.len() as f32 * row_h;
    let area = Rect::from_min_size(origin, vec2(w, total_h.max(1.0)));
    abs_ui(ui, area, |ui| {
        for (i, ar) in artists.iter().enumerate() {
            let rect =
                Rect::from_min_size(pos2(origin.x, origin.y + i as f32 * row_h), vec2(w, row_h));
            let resp = ui.allocate_rect(rect, Sense::click());
            let hovered = pointer_in(ui, rect);
            let ht = theme::animate_hover(ui.ctx(), resp.id, hovered);
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if ht > 0.001 {
                theme::fill_rrect(ui.painter(), rect, 8.0, theme::hover_alpha(th, (0x0A as f32 * ht).round() as u8));
            }
            let name = if ar.name.is_empty() {
                i18n::t("Unknown artist")
            } else {
                ar.name.as_str()
            };
            draw_row_text(
                ui,
                Rect::from_min_max(
                    pos2(rect.left() + 8.0, rect.top()),
                    pos2(rect.right() - 8.0, rect.bottom()),
                ),
                name,
                14.0,
                th.text,
                Align::Min,
                false,
                true,
            );
            if resp.secondary_clicked() {
                open_menu(app, ui, MenuTarget::Artist(ar.clone()), rect.center());
            } else if resp.clicked() {
                app.open_artist(ar.clone());
            }
        }
    });
    total_h
}

fn draw_favorites(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme, sc: f32) {
    let left = rect.left() + 34.0;
    let right = (rect.right() - 34.0).max(left + 80.0);
    let full_w = right - left;
    let top = rect.top() + 92.0 * sc;
    let loading = !app.favorites_loaded && app.prefetch_started;
    if loading {
        let h = draw_page_header(
            ui,
            left,
            top,
            full_w,
            "Favorites",
            i18n::t("Loading favorites..."),
            th,
        );
        let content_top = top + h + 4.0;
        paged_scroll(
            ui,
            app,
            rect,
            content_top,
            "favorites:loading",
            |_app, _ui, _origin, _w| 0.0,
        );
        return;
    }
    let starred = app.starred.clone();
    let total_items = starred.artists.len() + starred.albums.len() + starred.songs.len();
    let total_pages = ((total_items + FAVORITES_PAGE_SIZE - 1) / FAVORITES_PAGE_SIZE).max(1);
    let mut cur = app.ui.page_favorites.max(1).min(total_pages);
    app.ui.page_favorites = cur;
    let (header_h, go) = draw_paged_header(
        app,
        ui,
        th,
        left,
        top,
        full_w,
        "Favorites",
        "",
        cur,
        total_pages,
    );
    if let Some(p) = go {
        cur = p.max(1).min(total_pages);
        app.ui.page_favorites = cur;
        app.ui.scroll_to_top = true;
    }
    let content_top = top + header_h + 4.0;
    let key = format!("favorites:{}", cur);
    paged_scroll(ui, app, rect, content_top, &key, |app, ui, origin, w| {
        if total_items == 0 {
            return draw_empty_msg(ui, origin.x, origin.y, w, "No favorites yet.", th);
        }
        let start_idx = (cur - 1) * FAVORITES_PAGE_SIZE;
        let end_idx = (start_idx + FAVORITES_PAGE_SIZE).min(total_items);
        let mut page_artists: Vec<Artist> = Vec::new();
        let mut page_albums: Vec<Album> = Vec::new();
        let mut page_songs: Vec<Song> = Vec::new();
        let mut idx = 0usize;
        for a in &starred.artists {
            if idx >= start_idx && idx < end_idx {
                page_artists.push(a.clone());
            }
            idx += 1;
        }
        for a in &starred.albums {
            if idx >= start_idx && idx < end_idx {
                page_albums.push(a.clone());
            }
            idx += 1;
        }
        for s in &starred.songs {
            if idx >= start_idx && idx < end_idx {
                page_songs.push(s.clone());
            }
            idx += 1;
        }
        let mut y = origin.y;
        let mut first = true;
        if !page_artists.is_empty() {
            if !first {
                y += 10.0;
            }
            first = false;
            y += draw_section_title(ui, th, origin.x, y, "Artists");
            y += 10.0;
            y += draw_favorite_artist_rows(app, ui, th, pos2(origin.x, y), w, &page_artists);
        }
        if !page_albums.is_empty() {
            if !first {
                y += 10.0;
            }
            first = false;
            y += draw_section_title(ui, th, origin.x, y, "Albums");
            y += 10.0;
            y += album_grid_at(app, ui, th, pos2(origin.x, y), w, &page_albums);
        }
        if !page_songs.is_empty() {
            if !first {
                y += 10.0;
            }
            y += draw_section_title(ui, th, origin.x, y, "Songs");
            y += 10.0;
            y += song_table_block(
                app,
                ui,
                th,
                pos2(origin.x, y),
                w,
                &page_songs,
                false,
                false,
                false,
                "favorites",
            );
        }
        y - origin.y
    });
}

fn draw_playlists(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme, sc: f32) {
    let loading = app.playlists_loading && !app.playlists_loaded;
    page_scroll_core(
        ui,
        app,
        rect,
        92.0 * sc,
        "playlists",
        |app, ui, origin, w| {
            let x = origin.x;
            let mut y = origin.y;
            let header_h = draw_page_header(ui, x, y, w, "Playlists", "", th);
            let action_rect = if w >= 164.0 + 300.0 {
                Rect::from_min_size(pos2(x + w - 164.0, y + 22.0), vec2(164.0, 38.0))
            } else {
                Rect::from_min_size(pos2(x, y + header_h + 8.0), vec2(164.0f32.min(w), 38.0))
            };
            let clicked = abs_ui(ui, action_rect, |ui| {
                go_button(
                    app,
                    ui,
                    th,
                    action_rect,
                    "New Playlist",
                    None,
                    true,
                    14.0,
                    false,
                )
            });
            let total_header = if w >= 164.0 + 300.0 {
                header_h.max(22.0 + 38.0)
            } else {
                header_h + 8.0 + 38.0
            };
            y += total_header;
            if clicked {
                app.ui.menu = Some(MenuTarget::CreatePlaylist(None));
                app.ui.menu_pos = ui
                    .ctx()
                    .pointer_interact_pos()
                    .unwrap_or_else(|| pos2(x + w - 100.0, origin.y + 120.0));
            }
            if loading {
                y += 14.0;
                y += draw_empty_msg(ui, x, y, w, i18n::t("Loading playlists..."), th);
                return y - origin.y;
            }
            let error = app.playlists_error.clone();
            if !error.is_empty() {
                y += 14.0;
                let retry = draw_error_banner(app, ui, th, pos2(x, y), w, &error, "Try again");
                if retry {
                    app.load_playlists();
                }
                y += 66.0;
                return y - origin.y;
            }
            let playlists = app.playlists.clone();
            if playlists.is_empty() {
                y += 14.0;
                y += draw_empty_msg(ui, x, y, w, "No playlists found.", th);
                return y - origin.y;
            }
            y += 16.0;
            y += playlist_grid_at(app, ui, th, pos2(x, y), w, &playlists);
            y - origin.y
        },
    );
}

// ---------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------

fn search_artist_rows(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    artists: &[Artist],
) -> f32 {
    let row_h = 42.0;
    let total_h = artists.len() as f32 * row_h;
    let area = Rect::from_min_size(origin, vec2(w, total_h.max(1.0)));
    abs_ui(ui, area, |ui| {
        for (i, ar) in artists.iter().enumerate() {
            let rect =
                Rect::from_min_size(pos2(origin.x, origin.y + i as f32 * row_h), vec2(w, row_h));
            let parent = ui.allocate_rect(rect, Sense::click());
            let hovered = pointer_in(ui, rect);
            let ht = theme::animate_hover(ui.ctx(), parent.id, hovered);
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if ht > 0.001 {
                theme::fill_rrect(ui.painter(), rect, 8.0, theme::hover_alpha(th, (0x0A as f32 * ht).round() as u8));
            }
            let btn_size = 30.0f32.min((row_h - 8.0).max(20.0));
            let btn_rect = Rect::from_center_size(
                pos2(rect.right() - 8.0 - btn_size * 0.5, rect.center().y),
                Vec2::splat(btn_size),
            );
            let mut name_right = btn_rect.left() - 10.0;
            if w >= 390.0 {
                let label_right = btn_rect.left() - 8.0;
                let label_left = label_right - 58.0;
                draw_row_text(
                    ui,
                    Rect::from_min_max(
                        pos2(label_left, rect.top()),
                        pos2(label_right, rect.bottom()),
                    ),
                    i18n::t("Artist"),
                    12.0,
                    th.muted,
                    Align::Max,
                    false,
                    false,
                );
                name_right = label_left - 8.0;
            }
            let name = if ar.name.is_empty() {
                i18n::t("Unknown artist")
            } else {
                ar.name.as_str()
            };
            draw_row_text(
                ui,
                Rect::from_min_max(
                    pos2(rect.left() + 10.0, rect.top()),
                    pos2(name_right.max(rect.left() + 34.0), rect.bottom()),
                ),
                name,
                14.0,
                th.text,
                Align::Min,
                false,
                true,
            );
            let play_clicked = circle_play(
                app,
                ui,
                th,
                btn_rect.center(),
                btn_size,
                play_icon_size(btn_size),
                1.0,
            );
            if play_clicked {
                app.play_artist(ar);
            } else if parent.secondary_clicked() {
                open_menu(app, ui, MenuTarget::Artist(ar.clone()), rect.center());
            } else if parent.clicked() {
                app.open_artist(ar.clone());
            }
        }
    });
    total_h
}

fn search_album_rows(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    albums: &[Album],
) -> f32 {
    let row_h = 58.0;
    let total_h = albums.len() as f32 * row_h;
    let area = Rect::from_min_size(origin, vec2(w, total_h.max(1.0)));
    abs_ui(ui, area, |ui| {
        for (i, al) in albums.iter().enumerate() {
            let rect =
                Rect::from_min_size(pos2(origin.x, origin.y + i as f32 * row_h), vec2(w, row_h));
            let parent = ui.allocate_rect(rect, Sense::click());
            let hovered = pointer_in(ui, rect);
            let ht = theme::animate_hover(ui.ctx(), parent.id, hovered);
            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if ht > 0.001 {
                theme::fill_rrect(ui.painter(), rect, 9.0, theme::hover_alpha(th, (0x0A as f32 * ht).round() as u8));
            }
            let cover_size = 44.0;
            let cover_rect = Rect::from_min_size(
                pos2(rect.left() + 10.0, rect.center().y - cover_size * 0.5),
                Vec2::splat(cover_size),
            );
            let title = if al.name.is_empty() {
                i18n::t("Unknown album")
            } else {
                al.name.as_str()
            };
            let cid = al.cover_id();
            widgets::paint_cover(
                ui,
                &mut app.images,
                cover_rect,
                title,
                &al.id,
                &cid,
                8.0,
                if hovered { 1.0 } else { 0.0 },
            );
            let btn_size = 32.0f32.min((row_h - 14.0).max(22.0));
            let btn_rect = Rect::from_center_size(
                pos2(rect.right() - 8.0 - btn_size * 0.5, rect.center().y),
                Vec2::splat(btn_size),
            );
            let text_x = rect.left() + 10.0 + cover_size + 12.0;
            let mut text_right = btn_rect.left() - 10.0;
            if w >= 420.0 {
                let label_right = btn_rect.left() - 8.0;
                let label_left = label_right - 64.0;
                draw_row_text(
                    ui,
                    Rect::from_min_max(
                        pos2(label_left, rect.top()),
                        pos2(label_right, rect.bottom()),
                    ),
                    i18n::t("Album"),
                    12.0,
                    th.muted,
                    Align::Max,
                    false,
                    false,
                );
                text_right = label_left - 8.0;
            }
            text_right = text_right.max(text_x + 24.0);
            draw_row_text(
                ui,
                Rect::from_min_max(
                    pos2(text_x, rect.top() + 10.0),
                    pos2(text_right, rect.top() + 30.0),
                ),
                title,
                14.0,
                th.text,
                Align::Min,
                false,
                true,
            );
            let artist = if al.artist.is_empty() {
                i18n::t("Unknown artist")
            } else {
                al.artist.as_str()
            };
            draw_row_text(
                ui,
                Rect::from_min_max(
                    pos2(text_x, rect.top() + 30.0),
                    pos2(text_right, rect.top() + 48.0),
                ),
                artist,
                12.0,
                th.muted,
                Align::Min,
                false,
                true,
            );
            let play_clicked = circle_play(
                app,
                ui,
                th,
                btn_rect.center(),
                btn_size,
                play_icon_size(btn_size),
                1.0,
            );
            if play_clicked {
                app.play_album_id(&al.id);
            } else if parent.secondary_clicked() {
                open_menu(app, ui, MenuTarget::Album(al.clone()), rect.center());
            } else if parent.clicked() {
                app.open_album(al.clone());
            }
        }
    });
    total_h
}

fn draw_search(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme, sc: f32) {
    let state = app.search.clone();
    let q = state.query.clone();
    let key = format!("search:{}", q);
    page_scroll_core(ui, app, rect, 92.0 * sc, &key, |app, ui, origin, w| {
        let x = origin.x;
        let mut y = origin.y;
        if q.is_empty() {
            let h = draw_page_header(ui, x, y, w, "Search", "", th);
            y += h + 14.0;
            y += draw_empty_msg(
                ui,
                x,
                y,
                w,
                "Type a query above and press Enter to search songs, albums and artists.",
                th,
            );
            return y - origin.y;
        }
        if state.loading {
            let sub = i18n::tf("Searching for \"{}\"...", &[&q]);
            return draw_page_header(ui, x, y, w, "Search", &sub, th);
        }
        if !state.error.is_empty() {
            let h = draw_page_header(ui, x, y, w, "Search", "", th);
            y += h + 14.0;
            if state.error == "not connected" {
                y += draw_empty_msg(
                    ui,
                    x,
                    y,
                    w,
                    "Connect to your server to search your library.",
                    th,
                );
            } else {
                let err = state.error.clone();
                let retry = draw_error_banner(app, ui, th, pos2(x, y), w, &err, "Try again");
                if retry {
                    app.start_search(&q);
                }
                y += 66.0;
            }
            return y - origin.y;
        }
        let subtitle = if q.is_empty() { i18n::t("Results") } else { q.as_str() };
        let h = draw_page_header(ui, x, y, w, "Search", subtitle, th);
        y += h;
        let res = state.result.clone();
        if res.artists.is_empty() && res.albums.is_empty() && res.songs.is_empty() {
            y += 14.0;
            y += draw_empty_msg(ui, x, y, w, "No results found. Try a different search.", th);
            return y - origin.y;
        }
        y += 10.0;
        let mut first = true;
        if !res.artists.is_empty() {
            if !first {
                y += 10.0;
            }
            first = false;
            y += draw_section_title(ui, th, x, y, "Artists");
            y += 10.0;
            y += search_artist_rows(app, ui, th, pos2(x, y), w, &res.artists);
        }
        if !res.albums.is_empty() {
            if !first {
                y += 10.0;
            }
            first = false;
            y += draw_section_title(ui, th, x, y, "Albums");
            y += 10.0;
            y += search_album_rows(app, ui, th, pos2(x, y), w, &res.albums);
        }
        if !res.songs.is_empty() {
            if !first {
                y += 10.0;
            }
            y += draw_section_title(ui, th, x, y, "Songs");
            y += 10.0;
            y += song_table_block(
                app,
                ui,
                th,
                pos2(x, y),
                w,
                &res.songs,
                false,
                true,
                true,
                "search",
            );
        }
        y - origin.y
    });
}

// ---------------------------------------------------------------------------
// Detail pages
// ---------------------------------------------------------------------------

fn detail_cover_size(w: f32, size_dp: f32) -> f32 {
    let mut size = size_dp;
    if size > w * 62.0 / 100.0 {
        size = w * 62.0 / 100.0;
    }
    if size < 150.0 {
        size = 150.0f32.min(w);
    }
    size
}

fn detail_title_size(w: f32) -> f32 {
    let mut size = 98.0f32;
    let r = 620.0f32;
    if w < r {
        size = 98.0 * w / r;
        if size < 52.0 {
            size = 52.0;
        }
    }
    size
}

fn draw_detail_title(ui: &Ui, th: &Theme, origin: Pos2, w: f32, title: &str) -> f32 {
    let size = detail_title_size(w);
    let lines = flow_text_wrap(
        ui,
        origin.x,
        origin.y,
        title,
        size,
        true,
        th.text,
        w.max(40.0),
    );
    lines as f32 * vavin_line_h(size)
}

fn draw_detail_cover(
    app: &mut App,
    ui: &mut Ui,
    origin: Pos2,
    size: f32,
    title: &str,
    key: &str,
    cover_id: &str,
) {
    let r = Rect::from_min_size(origin, Vec2::splat(size));
    theme::shadow_rrect(ui.painter(), r, 12.0, 10.0, 120);
    widgets::paint_cover(ui, &mut app.images, r, title, key, cover_id, 12.0, 0.0);
}

fn album_detail_view(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    aw: &AlbumWithSongs,
    origin: Pos2,
    w: f32,
) -> f32 {
    let album = &aw.album;
    let title = if album.name.is_empty() {
        i18n::t("Album")
    } else {
        album.name.as_str()
    };
    let x = origin.x;
    let mut y = origin.y;
    let size = detail_cover_size(w, 332.0);
    let cover_id = if album.cover_art.is_empty() {
        album.id.clone()
    } else {
        album.cover_art.clone()
    };
    draw_detail_cover(app, ui, pos2(x, y), size, title, &album.id, &cover_id);
    y += size + 26.0;
    y += draw_detail_title(ui, th, pos2(x, y), w, title);
    y += 6.0;
    let refs = app.artist_refs_for_album(album);
    let count = if aw.songs.is_empty() {
        album.song_count.max(0) as usize
    } else {
        aw.songs.len()
    };
    let mut meta_parts: Vec<String> = Vec::new();
    if album.year > 0 {
        meta_parts.push(format!("{}", album.year));
    }
    meta_parts.push(songs_label(count));
    let rest = meta_parts.join(" · ");
    let meta_rect = Rect::from_min_size(pos2(x, y), vec2(w, 400.0));
    let (mh, clicked_artist) = abs_ui(ui, meta_rect, |ui| {
        meta_line(ui, th, pos2(x, y), w, &refs, &rest, 16.0)
    });
    y += mh + 10.0;
    if let Some(a) = clicked_artist {
        app.open_artist(Artist {
            id: a.id,
            name: a.name,
            ..Default::default()
        });
    }
    let starred = app.is_album_starred(album);
    let fav_label = if starred {
        "Remove from favorites"
    } else {
        "Add to favorites"
    };
    let fav_w = (widgets::text_size(ui, i18n::t(fav_label), widgets::font(15.0)).x
        + 15.0
        + 8.0
        + 46.0)
        .ceil();
    let btns = [
        ("Play", Some("play"), 104.0, false),
        ("Shuffle", Some("shuffle"), 148.0, false),
        ("Download Album", Some("download"), 216.0, false),
        (fav_label, Some("heart"), fav_w, starred),
    ];
    let (bh, clicked) = action_buttons_flow(app, ui, th, pos2(x, y), w, 38.0, &btns);
    y += bh + 16.0;
    match clicked {
        Some(0) => {
            if !aw.songs.is_empty() {
                app.play_list(&aw.songs, 0, false);
            }
        }
        Some(1) => {
            if !aw.songs.is_empty() {
                app.play_list(&aw.songs, 0, true);
            }
        }
        Some(2) => {
            app.download_album(album);
        }
        Some(3) => {
            app.toggle_album_favorite(album);
        }
        _ => {}
    }
    if aw.songs.is_empty() {
        y += draw_empty_msg(ui, x, y, w, "This album has no songs.", th);
    } else {
        let table_key = format!("detail:album:{}", album.id);
        y += song_table_block(
            app,
            ui,
            th,
            pos2(x, y),
            w,
            &aw.songs,
            true,
            false,
            false,
            &table_key,
        );
    }
    y - origin.y
}

fn album_release_sort_key(album: &Album) -> String {
    let release = album.release_date.trim();
    if !release.is_empty() {
        return release.to_string();
    }
    let original = album.original_release_date.trim();
    if !original.is_empty() {
        return original.to_string();
    }
    if album.year > 0 {
        return format!("{:04}-01-01", album.year);
    }
    String::new()
}

fn sort_albums_by_release_date(albums: &mut [Album]) {
    albums.sort_by(|a, b| {
        album_release_sort_key(b)
            .cmp(&album_release_sort_key(a))
            .then_with(|| cmp_text_folded(&a.name, &b.name))
    });
}

fn artist_detail_view(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    aw: &ArtistWithAlbums,
    origin: Pos2,
    w: f32,
) -> f32 {
    let artist = &aw.artist;
    let title = if artist.name.is_empty() {
        i18n::t("Unknown artist")
    } else {
        artist.name.as_str()
    };
    let x = origin.x;
    let mut y = origin.y;
    let size = detail_cover_size(w, 300.0);
    let cover_id = if artist.cover_art.is_empty() {
        artist.id.clone()
    } else {
        artist.cover_art.clone()
    };
    draw_detail_cover(app, ui, pos2(x, y), size, title, &artist.id, &cover_id);
    y += size + 24.0;
    y += draw_detail_title(ui, th, pos2(x, y), w, title);
    y += 6.0;
    flow_text_top(
        ui,
        x,
        y,
        &albums_label(aw.albums.len()),
        16.0,
        false,
        th.text_dim,
    );
    y += body_line_h(16.0);
    y += 10.0;
    let btns = [("Play", Some("play"), 104.0, false)];
    let (bh, clicked) = action_buttons_flow(app, ui, th, pos2(x, y), w, 38.0, &btns);
    y += bh + 22.0;
    if clicked == Some(0) {
        app.play_artist(artist);
    }
    if aw.albums.is_empty() {
        y += draw_empty_msg(ui, x, y, w, "No albums found yet.", th);
    } else {
        let mut albums = aw.albums.clone();
        sort_albums_by_release_date(&mut albums);
        y += draw_section_title(ui, th, x, y, "Albums");
        y += 10.0;
        y += album_grid_at(app, ui, th, pos2(x, y), w, &albums);
    }
    let tracks = app.artist_songs(artist);
    y += 26.0;
    y += draw_section_title(ui, th, x, y, "Songs");
    y += 10.0;
    if tracks.is_empty() {
        let msg = if app.prefetch_started && !app.songs_loaded {
            "Loading songs..."
        } else {
            "No songs found."
        };
        y += draw_empty_msg(ui, x, y, w, msg, th);
    } else {
        let table_key = format!("detail:artist:{}", artist.id);
        y += song_table_block(
            app,
            ui,
            th,
            pos2(x, y),
            w,
            &tracks,
            false,
            false,
            false,
            &table_key,
        );
    }
    y - origin.y
}

fn playlist_detail_view(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    pw: &PlaylistWithSongs,
    origin: Pos2,
    w: f32,
) -> f32 {
    let pl = &pw.playlist;
    let title = if pl.name.is_empty() {
        i18n::t("Playlist")
    } else {
        pl.name.as_str()
    };
    let x = origin.x;
    let mut y = origin.y;
    let size = detail_cover_size(w, 300.0);
    let cover_id = if pl.cover_art.is_empty() {
        pl.id.clone()
    } else {
        pl.cover_art.clone()
    };
    draw_detail_cover(app, ui, pos2(x, y), size, title, &pl.id, &cover_id);
    y += size + 24.0;
    y += draw_detail_title(ui, th, pos2(x, y), w, title);
    y += 6.0;
    let count = pw.entries.len();
    let dur: i64 = if pl.duration > 0 {
        pl.duration as i64
    } else {
        pw.entries.iter().map(|s| s.duration as i64).sum()
    };
    let mut meta = songs_label(count);
    if dur > 0 {
        meta.push_str(&format!(" · {}", format_duration(dur)));
    }
    let maxw = w.min(900.0).max(80.0);
    let lines = flow_text_wrap(ui, x, y, &meta, 16.0, false, th.text_dim, maxw);
    y += lines as f32 * body_line_h(16.0);
    y += 10.0;
    let empty_pl = pw.entries.is_empty();
    let btns: Vec<(&str, Option<&str>, f32, bool)> = vec![
        ("Play", Some("play"), 104.0, false),
        ("Shuffle", Some("shuffle"), 148.0, false),
        ("Download", Some("download"), 136.0, false),
        ("Rename", Some("note"), 136.0, false),
        ("Delete", Some("close"), 126.0, false),
    ];
    // Draw with disabled state for first three when empty.
    let mut placements: Vec<(usize, Pos2)> = Vec::new();
    let mut bx = 0.0f32;
    let mut by = 0.0f32;
    for (i, it) in btns.iter().enumerate() {
        let bw = it.2;
        if bx > 0.0 && bx + bw > w {
            bx = 0.0;
            by += 38.0 + 8.0;
        }
        placements.push((i, pos2(x + bx, y + by)));
        bx += bw + 10.0;
    }
    let bh = by + 38.0;
    let mut clicked: Option<usize> = None;
    let bounding = Rect::from_min_size(pos2(x, y), vec2(w.max(80.0), bh.max(1.0)));
    abs_ui(ui, bounding, |ui| {
        for (i, pos) in placements {
            let it = &btns[i];
            let rect = Rect::from_min_size(pos, vec2(it.2, 38.0));
            let disabled = empty_pl && i < 3;
            if go_button(app, ui, th, rect, it.0, it.1, false, 15.0, disabled) {
                clicked = Some(i);
            }
        }
    });
    y += bh + 16.0;
    match clicked {
        Some(0) => {
            if !pw.entries.is_empty() {
                app.play_list(&pw.entries, 0, false);
            }
        }
        Some(1) => {
            if !pw.entries.is_empty() {
                app.play_list(&pw.entries, 0, true);
            }
        }
        Some(2) => {
            if !pw.entries.is_empty() {
                app.download_playlist(pl);
            }
        }
        Some(3) => {
            app.open_playlist_rename(&pl.id, &pl.name);
            app.ui.menu_pos = ui
                .ctx()
                .pointer_interact_pos()
                .unwrap_or_else(|| pos2(x + 240.0, y - 16.0));
        }
        Some(4) => {
            app.open_playlist_delete(&pl.id, &pl.name);
            app.ui.menu_pos = ui
                .ctx()
                .pointer_interact_pos()
                .unwrap_or_else(|| pos2(x + 240.0, y - 16.0));
        }
        _ => {}
    }
    if pw.entries.is_empty() {
        y += draw_empty_msg(ui, x, y, w, "No songs in this playlist.", th);
    } else {
        // Go reserves a 38dp remove column on the right.
        let remove_w = 38.0;
        let table_w = if w - remove_w >= 220.0 {
            w - remove_w
        } else {
            w
        };
        let use_remove = table_w < w;
        let table_top = y;
        let table_key = format!("detail:playlist:{}", pl.id);
        let mut sorted_entries: Vec<Song>;
        let displayed_entries: &[Song] = if let Some(sort) = app.ui.song_sort.get(&table_key).copied() {
            sorted_entries = pw.entries.clone();
            sort_songs(&mut sorted_entries, sort, &app.ratings);
            &sorted_entries
        } else {
            &pw.entries
        };
        y += song_table_block(
            app,
            ui,
            th,
            pos2(x, y),
            table_w,
            displayed_entries,
            false,
            false,
            false,
            &table_key,
        );
        if use_remove {
            let rows_area = Rect::from_min_size(
                pos2(x, table_top + 38.0),
                vec2(w, displayed_entries.len() as f32 * 40.0),
            );
            abs_ui(ui, rows_area, |ui| {
                for idx in 0..displayed_entries.len() {
                    let bs = 28.0;
                    let bx2 = x + table_w + (remove_w - bs) * 0.5;
                    let by2 = rows_area.top() + idx as f32 * 40.0 + (40.0 - bs) * 0.5;
                    let brect = Rect::from_min_size(pos2(bx2, by2), Vec2::splat(bs));
                    let resp = widgets::icon_button(
                        ui,
                        &mut app.images,
                        brect,
                        "close",
                        14.0,
                        IconColor::Custom(th.muted),
                        th,
                        None,
                    );
                    if resp.clicked() {
                        let clicked_id = displayed_entries
                            .get(idx)
                            .map(|s| s.id.clone())
                            .unwrap_or_default();
                        let mut original_idx = None;
                        if let Some(detail) = app.detail.playlist.as_mut() {
                            let oi = if clicked_id.is_empty() {
                                (idx < detail.entries.len()).then_some(idx)
                            } else {
                                detail.entries.iter().position(|s| s.id == clicked_id)
                            };
                            if let Some(oi) = oi {
                                if oi < detail.entries.len() {
                                    detail.entries.remove(oi);
                                    detail.playlist.song_count = detail.entries.len() as i32;
                                }
                                original_idx = Some(oi);
                            }
                        }
                        if let (Some(client), Some(oi)) = (app.client.clone(), original_idx) {
                            let pid = pl.id.clone();
                            let tx = app.tx.clone();
                            let rem = vec![oi as i32];
                            std::thread::spawn(move || {
                                let res = client.update_playlist(&pid, None, None, None, &[], &rem);
                                let _ = tx.send(crate::state::BackendMsg::PlaylistMutation {
                                    note: if res.is_ok() {
                                        StatusNote::success(i18n::t("Removed from playlist."))
                                    } else {
                                        StatusNote::error(i18n::tf(
                                            "Playlist error: {}",
                                            &[&res.unwrap_err().to_string()],
                                        ))
                                    },
                                    refresh: true,
                                });
                            });
                        }
                    }
                }
            });
        }
    }
    y - origin.y
}

fn draw_detail(
    app: &mut App,
    ui: &mut Ui,
    rect: Rect,
    th: &Theme,
    sc: f32,
    kind: DetailKind,
    id: String,
) {
    let state = app.detail.clone();
    let key = format!("detail:{}:{}", kind.as_str(), id);
    page_scroll_core(ui, app, rect, 78.0 * sc, &key, |app, ui, origin, w| {
        let header_title = match &kind {
            DetailKind::Album => "Album",
            DetailKind::Artist => "Artist",
            DetailKind::Playlist => "Playlist",
        };
        let x = origin.x;
        let y = origin.y;
        if state.loading {
            let h = draw_page_header(ui, x, y, w, header_title, "", th);
            let msg_h = draw_empty_msg(ui, x, y + h + 20.0, w, "Loading album...", th);
            return h + 20.0 + msg_h;
        }
        if !state.error.is_empty() {
            let h = draw_page_header(ui, x, y, w, header_title, "", th);
            let err = state.error.clone();
            let retry = draw_error_banner(app, ui, th, pos2(x, y + h + 16.0), w, &err, "Try again");
            if retry {
                if kind == DetailKind::Album {
                    app.open_album(Album {
                        id: id.clone(),
                        ..Default::default()
                    });
                } else if kind == DetailKind::Artist {
                    app.open_artist(Artist {
                        id: id.clone(),
                        ..Default::default()
                    });
                } else {
                    app.open_playlist(id.clone());
                }
            }
            return h + 16.0 + 66.0;
        }
        if kind == DetailKind::Album {
            if let Some(aw) = state.album.as_ref() {
                album_detail_view(app, ui, th, aw, origin, w)
            } else {
                draw_page_header(ui, x, y, w, "Album", "", th)
            }
        } else if kind == DetailKind::Artist {
            if let Some(aw) = state.artist.as_ref() {
                artist_detail_view(app, ui, th, aw, origin, w)
            } else {
                draw_page_header(ui, x, y, w, "Artist", "", th)
            }
        } else if let Some(pw) = state.playlist.as_ref() {
            playlist_detail_view(app, ui, th, pw, origin, w)
        } else {
            draw_page_header(ui, x, y, w, "Playlist", "", th)
        }
    });
}

// ---------------------------------------------------------------------------
// Shared helpers for Made For You, Wrapped and Radar
// ---------------------------------------------------------------------------

fn parse_hex_color(hex: &str) -> Option<Color32> {
    let raw = hex.trim();
    let s = raw.strip_prefix('#').unwrap_or(raw);
    if s.len() != 6 || !s.is_ascii() {
        return None;
    }
    let p = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok();
    Some(Color32::from_rgb(p(0)?, p(2)?, p(4)?))
}

/// Single-line heading text vertically centred in `rect` using Gio's 1.35
/// line-box estimate (the Vavin equivalent of `drawRowText`).
fn draw_row_heading(
    ui: &Ui,
    rect: Rect,
    text: &str,
    size: f32,
    color: Color32,
    ax: Align,
    truncate: bool,
) {
    if rect.width() <= 1.0 || rect.height() <= 1.0 || text.is_empty() {
        return;
    }
    let font = widgets::heading_font(size);
    let shown: Cow<'_, str> = if truncate {
        widgets::truncate_to_width_cow(ui, text, font.clone(), rect.width())
    } else {
        Cow::Borrowed(text)
    };
    if shown.is_empty() {
        return;
    }
    let y = rect.top() + (rect.height() - size * 1.35) / 2.0;
    let (x, align) = match ax {
        Align::Min => (rect.left(), Align2::LEFT_TOP),
        Align::Center => (rect.center().x, Align2::CENTER_TOP),
        Align::Max => (rect.right(), Align2::RIGHT_TOP),
    };
    let ui_clip = ui.clip_rect();
    let clip = ui_clip.intersect(Rect::from_min_max(
        pos2(rect.left(), ui_clip.top()),
        pos2(rect.right(), ui_clip.bottom()),
    ));
    if clip.width() <= 0.5 {
        return;
    }
    let painter = ui.painter().with_clip_rect(clip);
    painter.text(pos2(x, y), align, shown.as_ref(), font, color);
}

fn wrapped_text_lines(ui: &Ui, text: &str, size: f32, heading: bool, max_w: f32) -> usize {
    if text.is_empty() {
        return 0;
    }
    let font = if heading {
        widgets::heading_font(size)
    } else {
        widgets::font(size)
    };
    let painter = ui.painter().clone();
    let galley = painter.layout(text.to_string(), font, Color32::WHITE, max_w.max(10.0));
    galley.rows.len().max(1)
}

struct ActionSpec<'a> {
    label: &'a str,
    icon: Option<&'a str>,
    icon_size: f32,
    w: f32,
    accent: bool,
    flat: bool,
    disabled: bool,
    text_size: f32,
}

/// Gio-style button with secondary / accent / flat variants. `label` is
/// static UI copy and is translated.
#[allow(clippy::too_many_arguments)]
fn styled_button(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    rect: Rect,
    key: &str,
    label: &str,
    icon: Option<&str>,
    icon_size: f32,
    accent: bool,
    flat: bool,
    disabled: bool,
    text_size: f32,
) -> bool {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return false;
    }
    let label = i18n::t(label);
    let resp = ui.interact(
        rect,
        ui.make_persistent_id(("styled_btn", key)),
        if disabled {
            Sense::hover()
        } else {
            Sense::click()
        },
    );
    let hovered = !disabled && (resp.hovered() || pointer_in(ui, rect));
    let hover_t = if disabled { 0.0 } else { theme::animate_hover(ui.ctx(), resp.id, hovered) };
    let pressed = !disabled && resp.is_pointer_button_down_on();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter().clone();
    if accent {
        let mut base = theme::lerp_color(th.accent, th.text, 0.10 * hover_t);
        if pressed {
            base = theme::lerp_color(base, th.base, 0.12);
        }
        if disabled {
            base = theme::with_alpha(base, 0x66);
        }
        theme::fill_rrect(&painter, rect, 8.0, base);
    } else if flat {
        let a = 0x12 as f32 * hover_t + if pressed { 0.08 } else { 0.0 };
        if a > 0.5 {
            theme::fill_rrect(&painter, rect, 8.0, theme::surface_alpha(th, a.round().clamp(0.0, 255.0) as u8));
        }
    } else {
        let a = if disabled {
            0x0E
        } else {
            let v = 0x1B as f32 + (0x26 - 0x1B) as f32 * hover_t + if pressed { 0.08 } else { 0.0 };
            v.round().clamp(0.0, 255.0) as u8
        };
        theme::fill_rrect(&painter, rect, 8.0, theme::surface_alpha(th, a));
        theme::stroke_rrect(
            &painter,
            rect.shrink(0.5),
            8.0,
            1.0,
            theme::surface_alpha(th, 0x0C),
        );
    }
    let fg = if accent {
        th.accent_fg
    } else if disabled {
        th.faint
    } else if flat {
        th.text_dim
    } else {
        th.text
    };
    let icon_col = if accent {
        th.accent_fg
    } else if disabled {
        th.muted
    } else {
        th.text
    };
    let font = widgets::font(text_size);
    let tw = if label.is_empty() {
        0.0
    } else {
        widgets::text_size(ui, label, font).x
    };
    let isz = if icon.is_some() { icon_size } else { 0.0 };
    let gap = if icon.is_some() && !label.is_empty() {
        8.0
    } else {
        0.0
    };
    let total_w = isz + gap + tw;
    let start_x = rect.center().x - total_w * 0.5;
    if let Some(ic) = icon {
        let cr =
            Rect::from_center_size(pos2(start_x + isz * 0.5, rect.center().y), Vec2::splat(isz));
        widgets::paint_icon_centered(
            ui,
            &mut app.images,
            cr,
            ic,
            isz,
            IconColor::Custom(icon_col),
        );
    }
    if !label.is_empty() {
        if icon.is_some() {
            let lr = Rect::from_min_size(
                pos2(start_x + isz + gap, rect.top()),
                vec2(tw.max(1.0), rect.height()),
            );
            draw_row_text(ui, lr, label, text_size, fg, Align::Min, false, false);
        } else {
            draw_row_text(ui, rect, label, text_size, fg, Align::Center, false, true);
        }
    }
    resp.clicked() && !disabled
}

fn action_flow_height(specs: &[ActionSpec<'_>], max_w: f32, btn_h: f32) -> f32 {
    if specs.is_empty() {
        return 0.0;
    }
    let gap_x = 10.0;
    let gap_y = 8.0;
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    for spec in specs {
        let w = spec.w;
        if x > 0.0 && max_w > 0.0 && x + w > max_w {
            x = 0.0;
            y += btn_h + gap_y;
        }
        x += w + gap_x;
    }
    y + btn_h
}

fn styled_action_flow(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    key_prefix: &str,
    origin: Pos2,
    max_w: f32,
    btn_h: f32,
    specs: &[ActionSpec<'_>],
) -> (f32, Option<usize>) {
    if specs.is_empty() {
        return (0.0, None);
    }
    let gap_x = 10.0;
    let gap_y = 8.0;
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    let mut clicked = None;
    for (i, spec) in specs.iter().enumerate() {
        let w = spec.w;
        if x > 0.0 && max_w > 0.0 && x + w > max_w {
            x = 0.0;
            y += btn_h + gap_y;
        }
        let rect = Rect::from_min_size(pos2(origin.x + x, origin.y + y), vec2(w, btn_h));
        if styled_button(
            app,
            ui,
            th,
            rect,
            &format!("{}:{}", key_prefix, i),
            spec.label,
            spec.icon,
            spec.icon_size,
            spec.accent,
            spec.flat,
            spec.disabled,
            spec.text_size,
        ) {
            clicked = Some(i);
        }
        x += w + gap_x;
    }
    (y + btn_h, clicked)
}

#[allow(clippy::too_many_arguments)]
fn page_header_action(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    x: f32,
    y: f32,
    w: f32,
    title: &str,
    subtitle: &str,
    key: &str,
    label: &str,
    icon: Option<&str>,
    icon_size: f32,
    text_size: f32,
    action_w: f32,
    action_h: f32,
    disabled: bool,
) -> (f32, bool) {
    let subtitle = i18n::t(subtitle);
    let head_h = draw_page_header(ui, x, y, w, title, subtitle, th);
    if label.is_empty() {
        return (head_h, false);
    }
    let aw = action_w.min(w).max(1.0);
    let (rect, total) = if w >= aw + 300.0 {
        (
            Rect::from_min_size(pos2(x + w - aw, y + 22.0), vec2(aw, action_h)),
            head_h.max(22.0 + action_h),
        )
    } else {
        (
            Rect::from_min_size(pos2(x, y + head_h + 8.0), vec2(aw, action_h)),
            head_h + 8.0 + action_h,
        )
    };
    let clicked = styled_button(
        app, ui, th, rect, key, label, icon, icon_size, false, false, disabled, text_size,
    );
    (total, clicked)
}

// ---------------------------------------------------------------------------
// Made For You
// ---------------------------------------------------------------------------

fn mix_kind_label(kind: &str) -> &'static str {
    i18n::t(match kind {
        "time" => "For right now",
        "mood" => "Moods",
        "genre" => "Genres",
        "discovery" => "Discover",
        "retrospective" => "Retrospective",
        _ => "Mixes",
    })
}

fn mix_category_label(mix: &Mix) -> String {
    let cat = mix.category.trim();
    if cat.is_empty() {
        mix_kind_label(mix.kind.trim()).to_string()
    } else {
        i18n::t(cat).to_string()
    }
}

fn mix_display_title(mix: &Mix) -> String {
    let title = mix.title.trim();
    let title = if title.is_empty() { "Mix" } else { title };
    // Genre mix titles embed the server's genre spelling verbatim. Only the
    // "Mix" template is UI copy; the genre itself must never be translated.
    if mix.kind.trim().eq_ignore_ascii_case("genre") {
        if let Some(stem) = title.strip_suffix(" Mix") {
            let stem = stem.trim();
            if !stem.is_empty() {
                return i18n::tf("{} Mix", &[stem]);
            }
        }
        return title.to_string();
    }
    let translated = i18n::t(title);
    if translated == title {
        if let Some(stem) = title.strip_suffix(" Mix") {
            let stem = i18n::t(stem);
            return i18n::tf("{} Mix", &[stem]);
        }
    }
    translated.to_string()
}

fn mix_display_subtitle(mix: &Mix) -> String {
    let raw = mix.subtitle.trim();
    if let Some(genre) = raw
        .strip_prefix("Your ")
        .and_then(|rest| rest.strip_suffix(" favorites"))
    {
        let genre = if mix.kind.trim().eq_ignore_ascii_case("genre") {
            genre
        } else {
            i18n::t(genre)
        };
        return i18n::tf("Your {} favorites", &[genre]);
    }
    i18n::t(raw).to_string()
}

fn mix_duration(mix: &Mix) -> i64 {
    if mix.duration_seconds > 0 {
        mix.duration_seconds as i64
    } else {
        mix.songs.iter().map(|s| s.duration as i64).sum()
    }
}

fn mix_meta(mix: &Mix) -> String {
    let mut meta = songs_label(mix.songs.len());
    let dur = mix_duration(mix);
    if dur > 0 {
        meta.push_str(&format!(" · {}", format_duration(dur)));
    }
    meta
}

const MIX_PALETTES: [[&str; 3]; 12] = [
    ["#E4572E", "#F2A65A", "#2B1B17"],
    ["#2E86AB", "#A23B72", "#F18F01"],
    ["#5B8E7D", "#BC4B51", "#F4E285"],
    ["#7B2CBF", "#C77DFF", "#240046"],
    ["#0077B6", "#00B4D8", "#90E0EF"],
    ["#D62828", "#F77F00", "#FCBF49"],
    ["#386641", "#6A994E", "#A7C957"],
    ["#3A0CA3", "#4361EE", "#4CC9F0"],
    ["#9B2226", "#AE2012", "#EE9B00"],
    ["#264653", "#2A9D8F", "#E9C46A"],
    ["#8338EC", "#3A86FF", "#FF006E"],
    ["#FF6B6B", "#4ECDC4", "#1A535C"],
];

fn sha256_first_byte(data: &[u8]) -> u8 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let mut a = h[0];
        let mut b = h[1];
        let mut c = h[2];
        let mut d = h[3];
        let mut e = h[4];
        let mut f = h[5];
        let mut g = h[6];
        let mut hh = h[7];
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    (h[0] >> 24) as u8
}

fn mix_palette_for(key: &str) -> [&'static str; 3] {
    let idx =
        sha256_first_byte(format!("palette\0{}", key).as_bytes()) as usize % MIX_PALETTES.len();
    MIX_PALETTES[idx]
}

fn mix_palette(mix: &Mix) -> (Color32, Color32, Color32) {
    let def_key = if mix.id.trim().is_empty() {
        if mix.title.trim().is_empty() { "Mix" } else { mix.title.trim() }
    } else {
        mix.id.trim()
    };
    let (def_top, def_bot) = default_cover_colors(def_key);
    let def_mid = theme::lerp_color(def_top, def_bot, 0.5);
    // Go's generator derives the palette from SHA-256("palette\0" + id); mirror
    // that here so the card colours stay identical even if a mix carries a
    // stale palette from an older cache.
    if !mix.id.is_empty() {
        let pal = mix_palette_for(&mix.id);
        let c0 = parse_hex_color(pal[0]).unwrap_or(def_top);
        let c1 = parse_hex_color(pal[1]).unwrap_or(def_mid);
        let c2 = parse_hex_color(pal[2]).unwrap_or(def_bot);
        return (c0, c1, c2);
    }
    let pick = |hex: &str, fallback: Color32| -> Color32 {
        let raw = hex.trim();
        let stripped = raw.strip_prefix('#').unwrap_or(raw);
        if stripped.len() != 6 {
            return fallback;
        }
        parse_hex_color(raw).unwrap_or(fallback)
    };
    let p0 = if mix.palette[0].trim().is_empty() {
        mix.accent.as_str()
    } else {
        mix.palette[0].as_str()
    };
    let c0 = pick(p0, def_top);
    let c1 = pick(&mix.palette[1], def_mid);
    let c2 = pick(&mix.palette[2], def_bot);
    (c0, c1, c2)
}

fn mix_card_background(
    painter: &Painter,
    rect: Rect,
    radius: f32,
    mix: &Mix,
    th: &Theme,
    hover: f32,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let (c0, c1, c2) = mix_palette(mix);
    let hover = hover.clamp(0.0, 1.0);
    let mut top = theme::lerp_color(c0, c1, 0.18);
    top = theme::lerp_color(top, th.base, 0.46);
    let mut bot = theme::lerp_color(c2, th.base, 0.78);
    top = theme::lerp_color(top, th.text, 0.09 * hover);
    bot = theme::lerp_color(bot, th.text, 0.05 * hover);
    theme::shadow_rrect(painter, rect, radius, 5.0, 80);
    theme::gradient_rrect(painter, rect, radius, top, bot);
    theme::stroke_rrect(painter, rect.shrink(0.5), radius, 1.0, th.glass_hi);
    theme::stroke_rrect(painter, rect.shrink(1.5), radius, 1.0, th.glass_edge);
}

fn mix_hero_background(painter: &Painter, rect: Rect, radius: f32, mix: &Mix, th: &Theme) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let (c0, c1, c2) = mix_palette(mix);
    let mut top = theme::lerp_color(c0, c1, 0.18);
    top = theme::lerp_color(top, th.base, 0.44);
    let bot = theme::lerp_color(c2, th.base, 0.78);
    theme::shadow_rrect(painter, rect, radius, 8.0, 110);
    theme::gradient_rrect(painter, rect, radius, top, bot);
    theme::stroke_rrect(painter, rect.shrink(0.5), radius, 1.0, th.glass_hi);
    theme::stroke_rrect(painter, rect.shrink(1.5), radius, 1.0, th.glass_edge);
}

fn corner_radius_from(radii: [f32; 4]) -> egui::CornerRadius {
    egui::CornerRadius {
        nw: radii[0].clamp(0.0, 255.0) as u8,
        ne: radii[1].clamp(0.0, 255.0) as u8,
        sw: radii[3].clamp(0.0, 255.0) as u8,
        se: radii[2].clamp(0.0, 255.0) as u8,
    }
}

/// Rounded cover image with per-corner radii, used for the mix collage cells.
fn paint_mix_cell(
    ui: &mut Ui,
    images: &mut ImageCache,
    rect: Rect,
    title: &str,
    key: &str,
    cover_id: &str,
    radii: [f32; 4],
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let max_r = rect.width().min(rect.height()) * 0.5;
    let rad = [
        radii[0].clamp(0.0, max_r),
        radii[1].clamp(0.0, max_r),
        radii[2].clamp(0.0, max_r),
        radii[3].clamp(0.0, max_r),
    ];
    let painter = ui.painter().clone();
    if let Some(tex) = images.cover(ui.ctx(), cover_id, rect.width()) {
        let w = rect.width().max(1.0);
        let h = rect.height().max(1.0);
        let uv_for = |p: Pos2| Pos2::new((p.x - rect.min.x) / w, (p.y - rect.min.y) / h);
        let mut mesh = egui::Mesh::with_texture(tex);
        mesh.vertices.push(egui::epaint::Vertex {
            pos: rect.center(),
            uv: Pos2::new(0.5, 0.5),
            color: Color32::WHITE,
        });
        let mut perim: Vec<Pos2> = Vec::new();
        let segs = 6;
        let corners = [
            (
                Pos2::new(rect.min.x + rad[0], rect.min.y + rad[0]),
                std::f32::consts::PI,
                1.5 * std::f32::consts::PI,
                rad[0],
                rect.left_top(),
            ),
            (
                Pos2::new(rect.max.x - rad[1], rect.min.y + rad[1]),
                1.5 * std::f32::consts::PI,
                2.0 * std::f32::consts::PI,
                rad[1],
                rect.right_top(),
            ),
            (
                Pos2::new(rect.max.x - rad[2], rect.max.y - rad[2]),
                0.0,
                0.5 * std::f32::consts::PI,
                rad[2],
                rect.right_bottom(),
            ),
            (
                Pos2::new(rect.min.x + rad[3], rect.max.y - rad[3]),
                0.5 * std::f32::consts::PI,
                std::f32::consts::PI,
                rad[3],
                rect.left_bottom(),
            ),
        ];
        for (c, a0, a1, r, sharp) in corners {
            if r <= 0.5 {
                perim.push(sharp);
            } else {
                for i in 0..=segs {
                    let a = a0 + (a1 - a0) * (i as f32 / segs as f32);
                    perim.push(Pos2::new(c.x + r * a.cos(), c.y + r * a.sin()));
                }
            }
        }
        for p in &perim {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: *p,
                uv: uv_for(*p),
                color: Color32::WHITE,
            });
        }
        let n = perim.len() as u32;
        for i in 0..n {
            let a = 1 + i;
            let b = 1 + (i + 1) % n;
            mesh.indices.extend_from_slice(&[0, a, b]);
        }
        painter.with_clip_rect(rect).add(egui::Shape::mesh(mesh));
    } else {
        let (top, bot) = default_cover_colors(if key.trim().is_empty() { title } else { key });
        let mid_y = rect.center().y;
        let cr_top = egui::CornerRadius {
            nw: rad[0].round() as u8,
            ne: rad[1].round() as u8,
            sw: 0,
            se: 0,
        };
        let cr_bot = egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: rad[3].round() as u8,
            se: rad[2].round() as u8,
        };
        painter.rect_filled(
            Rect::from_min_max(rect.min, pos2(rect.max.x, mid_y)),
            cr_top,
            top,
        );
        painter.rect_filled(
            Rect::from_min_max(pos2(rect.min.x, mid_y), rect.max),
            cr_bot,
            bot,
        );
        let ini = widgets::initials(title);
        let fsize = if ini.chars().count() <= 1 {
            rect.width() * 0.32
        } else {
            rect.width() * 0.26
        };
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            ini,
            widgets::heading_font(fsize.max(7.0)),
            Color32::from_white_alpha(0xCC),
        );
    }
}

fn mix_art(app: &mut App, ui: &mut Ui, th: &Theme, rect: Rect, mix: &Mix, radius: f32, hover: f32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let hovered = hover > 0.001;
    let hover_id = egui::Id::new(("mix_art_hover", &mix.id, rect.min.x.to_bits(), rect.min.y.to_bits(), rect.width().to_bits(), rect.height().to_bits()));
    let hover_anim = theme::animate_hover(ui.ctx(), hover_id, hovered);
    let (c0, c1, c2) = mix_palette(mix);
    let painter = ui.painter().clone();
    let top = theme::lerp_color(c0, th.base, 0.28);
    let bot = theme::lerp_color(c2, th.base, 0.56);
    theme::gradient_rrect(&painter, rect, radius, top, bot);
    let title = mix_display_title(mix);
    let arts: Vec<&str> = mix
        .cover_ids
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();
    if arts.len() >= 2 {
        let size = rect.width().min(rect.height());
        let gap = 2.0f32;
        let cell = ((size - gap) / 2.0).floor().max(1.0);
        let palette = [c0, c1, c2];
        for i in 0..4usize {
            let col = (i % 2) as f32;
            let row = (i / 2) as f32;
            let rr = Rect::from_min_size(
                pos2(
                    rect.left() + col * (cell + gap),
                    rect.top() + row * (cell + gap),
                ),
                Vec2::splat(cell),
            );
            let corners = match i {
                0 => [radius, 0.0, 0.0, 0.0],
                1 => [0.0, radius, 0.0, 0.0],
                2 => [0.0, 0.0, 0.0, radius],
                _ => [0.0, 0.0, radius, 0.0],
            };
            if i < arts.len() {
                let key = format!("{}:art:{}", mix.id, i);
                paint_mix_cell(ui, &mut app.images, rr, &title, &key, arts[i], corners);
            } else {
                let fill = theme::lerp_color(palette[i % palette.len()], th.base, 0.42);
                painter.rect_filled(rr, corner_radius_from(corners), fill);
            }
        }
    } else if arts.len() == 1 {
        let key = format!("{}:art", mix.id);
        widgets::paint_cover(ui, &mut app.images, rect, &title, &key, arts[0], radius, hover);
    } else {
        let category = mix_category_label(mix);
        let label = if category.trim().is_empty() {
            title.as_str()
        } else {
            category.as_str()
        };
        let ini = widgets::initials(label);
        let fsize = rect.width().min(rect.height()) * 0.34;
        widgets::paint_text(
            ui,
            rect,
            &ini,
            widgets::heading_font(fsize),
            Color32::from_white_alpha(0xD8),
            Align2::CENTER_CENTER,
            false,
        );
    }
    if arts.len() != 1 && hover_anim > 0.001 {
        let amount = hover_anim.clamp(0.0, 1.0);
        painter.rect_filled(
            rect,
            egui::CornerRadius::same(radius.clamp(0.0, 255.0) as u8),
            Color32::from_black_alpha((0x52 as f32 * amount) as u8),
        );
    }
    theme::stroke_rrect(
        &painter,
        rect.shrink(0.5),
        radius,
        1.0,
        Color32::from_white_alpha(0x22),
    );
}

fn mix_card(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    rect: Rect,
    mix: &Mix,
    idx: usize,
    key_prefix: &str,
) -> bool {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return false;
    }
    let key = format!("{}:mix:{}:{}", key_prefix, idx, mix.id);
    let resp = ui.interact(
        rect,
        ui.make_persistent_id(("mix_card", &key)),
        Sense::click(),
    );
    let hovered = resp.hovered() || pointer_in(ui, rect);
    let hover_t = theme::animate_hover(ui.ctx(), resp.id, hovered);
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter().clone();
    mix_card_background(
        &painter,
        rect,
        15.0,
        mix,
        th,
        hover_t,
    );
    let pad = 14.0;
    let art = 48.0;
    let art_rect = Rect::from_min_size(pos2(rect.left() + pad, rect.top() + pad), Vec2::splat(art));
    mix_art(app, ui, th, art_rect, mix, 11.0, if hovered { 1.0 } else { 0.0 });
    let cat = mix_category_label(mix).to_uppercase();
    let cat_rect = Rect::from_min_max(
        pos2(art_rect.right() + 10.0, rect.top() + pad),
        pos2(rect.right() - pad, rect.top() + pad + 16.0),
    );
    if cat_rect.width() > 12.0 {
        draw_row_text(
            ui,
            cat_rect,
            &cat,
            10.0,
            th.text_dim,
            Align::Max,
            true,
            true,
        );
    }
    let ty = pad + art + 10.0;
    draw_row_text(
        ui,
        Rect::from_min_max(
            pos2(rect.left() + pad, rect.top() + ty),
            pos2(rect.right() - pad, rect.top() + ty + 24.0),
        ),
        &mix_display_title(mix),
        18.0,
        th.text,
        Align::Min,
        true,
        true,
    );
    let sy = ty + 24.0;
    let subtitle = mix_display_subtitle(mix);
    if !subtitle.is_empty() {
        draw_row_text(
            ui,
            Rect::from_min_max(
                pos2(rect.left() + pad, rect.top() + sy),
                pos2(rect.right() - pad, rect.top() + sy + 18.0),
            ),
            &subtitle,
            12.0,
            th.text_dim,
            Align::Min,
            false,
            true,
        );
    }
    let fy_rel = (rect.height() - pad - 18.0).max(sy + 18.0);
    let meta = mix_meta(mix);
    draw_row_text(
        ui,
        Rect::from_min_max(
            pos2(rect.left() + pad, rect.top() + fy_rel),
            pos2(rect.right() - pad, rect.top() + fy_rel + 18.0),
        ),
        &meta,
        12.0,
        th.muted,
        Align::Min,
        false,
        true,
    );
    resp.clicked()
}

fn mix_grid(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    key_prefix: &str,
    mixes: &[&Mix],
) -> f32 {
    if mixes.is_empty() {
        return 0.0;
    }
    let gap = 18.0f32;
    let mut min_w = 210.0f32;
    if min_w > w {
        min_w = 140.0f32.max(w);
    }
    let cols = (((w + gap) / (min_w + gap)).floor() as usize).clamp(1, 4);
    let card_w = ((w - gap * (cols as f32 - 1.0)) / cols as f32).max(1.0);
    let card_h = 178.0f32;
    let rows = (mixes.len() + cols - 1) / cols;
    let total_h = rows as f32 * card_h + rows.saturating_sub(1) as f32 * gap;
    let mut click_id: Option<String> = None;
    for (i, mix) in mixes.iter().enumerate() {
        let mix = *mix;
        let x = (i % cols) as f32 * (card_w + gap);
        let y = (i / cols) as f32 * (card_h + gap);
        let rect = Rect::from_min_size(pos2(origin.x + x, origin.y + y), vec2(card_w, card_h));
        if mix_card(app, ui, th, rect, mix, i, key_prefix) && !mix.id.is_empty() {
            click_id = Some(mix.id.clone());
        }
    }
    if let Some(id) = click_id {
        app.ui.selected_mix_id = id;
        app.ui.scroll_to_top = true;
    }
    total_h
}

fn mix_groups<'a>(mixes: &'a [Mix]) -> Vec<(String, &'static str, Vec<&'a Mix>)> {
    let order = ["time", "mood", "genre", "discovery", "retrospective"];
    let mut groups: Vec<(String, &'static str, Vec<&'a Mix>)> = Vec::new();
    for kind in order {
        let matches: Vec<&Mix> = mixes.iter().filter(|m| m.kind.trim() == kind).collect();
        if !matches.is_empty() {
            groups.push((kind.to_string(), mix_kind_label(kind), matches));
        }
    }
    let extras: Vec<&Mix> = mixes
        .iter()
        .filter(|m| !order.contains(&m.kind.trim()))
        .collect();
    if !extras.is_empty() {
        groups.push(("extras".to_string(), i18n::t("Mixes"), extras));
    }
    groups
}

/// Made-for-you notice card; `title`/`body` are static UI copy and are
/// translated.
fn made_notice_card(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    title: &str,
    body: &str,
    action: Option<(&str, &str)>,
) -> bool {
    let title = i18n::t(title);
    let body = i18n::t(body);
    let has_action = action.is_some();
    let h = if has_action { 178.0 } else { 128.0 };
    let rect = Rect::from_min_size(origin, vec2(w, h));
    theme::glass_panel(ui.painter(), rect, 16.0, th);
    let pad = 24.0;
    draw_top_text(
        ui,
        Rect::from_min_size(
            pos2(rect.left() + pad, rect.top() + pad),
            vec2((w - 2.0 * pad).max(1.0), 30.0),
        ),
        title,
        20.0,
        th.text,
        Align::Min,
        true,
        false,
    );
    let body_top = pad + 36.0;
    widgets::paint_text_wrapped(
        ui,
        Rect::from_min_max(
            pos2(rect.left() + pad, rect.top() + body_top),
            pos2(rect.right() - pad, rect.top() + body_top + 42.0),
        ),
        body,
        widgets::font(14.0),
        th.text_dim,
        Align2::LEFT_TOP,
    );
    let mut clicked = false;
    if let Some((label, key)) = action {
        let bw = 184.0f32.min((w - 2.0 * pad).max(1.0));
        let bh = 38.0;
        let by = h - pad - bh;
        let btn_rect = Rect::from_min_size(pos2(rect.left() + pad, rect.top() + by), vec2(bw, bh));
        clicked = styled_button(
            app,
            ui,
            th,
            btn_rect,
            key,
            label,
            Some("repeat"),
            14.0,
            false,
            false,
            false,
            14.0,
        );
    }
    clicked
}

fn made_list_body(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    mixes: &[Mix],
    mixes_ready: bool,
    mixes_loading: bool,
    songs_loaded: bool,
) -> f32 {
    let mut y = origin.y;
    let (header_h, regen) = page_header_action(
        app,
        ui,
        th,
        origin.x,
        y,
        w,
        "Made For You",
        "Built from what you've been listening to",
        "made:regenerate",
        "Regenerate",
        Some("repeat"),
        14.0,
        14.0,
        200.0,
        38.0,
        false,
    );
    if regen {
        app.regenerate_mixes();
    }
    if !songs_loaded {
        y += header_h + 18.0;
        made_notice_card(
            app,
            ui,
            th,
            pos2(origin.x, y),
            w,
            "Loading your library...",
            "Building your mixes...",
            None,
        );
        return y + 128.0 - origin.y;
    }
    if !mixes_ready && mixes_loading {
        y += header_h + 18.0;
        made_notice_card(
            app,
            ui,
            th,
            pos2(origin.x, y),
            w,
            "Building your mixes...",
            "Built from what you've been listening to",
            None,
        );
        return y + 128.0 - origin.y;
    }
    if !mixes_ready || mixes.is_empty() {
        y += header_h + 18.0;
        let clicked = made_notice_card(
            app,
            ui,
            th,
            pos2(origin.x, y),
            w,
            "No mixes yet",
            "Your library is empty. Add some music to your server to get personal mixes.",
            Some(("Regenerate", "made:empty:regenerate")),
        );
        if clicked {
            app.regenerate_mixes();
        }
        return y + 178.0 - origin.y;
    }
    y += header_h + 22.0;
    let groups = mix_groups(mixes);
    for (gi, (kind, label, items)) in groups.iter().enumerate() {
        if gi > 0 {
            y += 22.0;
        }
        let title_h = vavin_line_h(30.0);
        draw_top_heading(
            ui,
            Rect::from_min_size(pos2(origin.x, y), vec2(w.max(10.0), title_h.max(1.0))),
            label,
            30.0,
            th.text,
            Align::Min,
        );
        y += title_h + 10.0;
        let key_prefix = format!("made:list:{}", kind);
        let grid_h = mix_grid(app, ui, th, pos2(origin.x, y), w, &key_prefix, items);
        y += grid_h;
    }
    y - origin.y
}

fn mix_detail_view(app: &mut App, ui: &mut Ui, th: &Theme, origin: Pos2, w: f32, mix: &Mix) -> f32 {
    let x = origin.x;
    let mut y = origin.y;
    let back_w = 196.0f32.min(w).max(1.0);
    let back_rect = Rect::from_min_size(pos2(x, y), vec2(back_w, 34.0));
    let back = styled_button(
        app,
        ui,
        th,
        back_rect,
        "made:back",
        "Back to mixes",
        Some("chevron-left"),
        14.0,
        false,
        true,
        false,
        14.0,
    );
    y += 34.0 + 14.0;
    if back {
        app.ui.selected_mix_id.clear();
        app.ui.scroll_to_top = true;
        return 48.0;
    }

    let title = mix_display_title(mix);
    let subtitle = mix_display_subtitle(mix);
    let category = mix_category_label(mix).to_uppercase();
    let meta = mix_meta(mix);
    let count = mix.songs.len();
    let wide = w >= 600.0;
    let inner_w = (w - 48.0).max(1.0);
    let art_size = if wide { 172.0 } else { 128.0f32.min(inner_w) };
    let info_x_rel = if wide { 24.0 + art_size + 24.0 } else { 24.0 };
    let info_top_rel = if wide { 24.0 } else { 24.0 + art_size + 16.0 };
    let info_w = if wide {
        (w - 24.0 - info_x_rel).max(80.0)
    } else {
        inner_w.max(80.0)
    };
    let title_size = if wide { 50.0 } else { 38.0 };
    let cat_h = body_line_h(11.0);
    let title_lines = wrapped_text_lines(ui, &title, title_size, true, info_w);
    let title_h = title_lines as f32 * vavin_line_h(title_size);
    let sub_h = if subtitle.is_empty() {
        0.0
    } else {
        wrapped_text_lines(ui, &subtitle, 15.0, false, info_w) as f32 * body_line_h(15.0)
    };
    let meta_h = body_line_h(14.0);
    let specs = [
        ActionSpec {
            label: "Play",
            icon: Some("play"),
            icon_size: 15.0,
            w: 108.0,
            accent: true,
            flat: false,
            disabled: count == 0,
            text_size: 15.0,
        },
        ActionSpec {
            label: "Shuffle",
            icon: Some("shuffle"),
            icon_size: 15.0,
            w: 144.0,
            accent: false,
            flat: false,
            disabled: count == 0,
            text_size: 15.0,
        },
        ActionSpec {
            label: "Regenerate",
            icon: Some("repeat"),
            icon_size: 15.0,
            w: 168.0,
            accent: false,
            flat: true,
            disabled: false,
            text_size: 15.0,
        },
    ];
    let actions_h = action_flow_height(&specs, info_w, 38.0);
    let mut info_h = cat_h;
    info_h += 8.0 + title_h;
    if !subtitle.is_empty() {
        info_h += 8.0 + sub_h;
    }
    info_h += 8.0 + meta_h;
    info_h += 8.0 + actions_h;
    let hero_h = if wide {
        (24.0 + art_size.max(info_h) + 24.0).max(80.0)
    } else {
        (24.0 + art_size + 16.0 + info_h + 24.0).max(80.0)
    };
    let hero_rect = Rect::from_min_size(pos2(x, y), vec2(w, hero_h));
    mix_hero_background(ui.painter(), hero_rect, 18.0, mix, th);
    let art_rect = Rect::from_min_size(pos2(x + 24.0, y + 24.0), Vec2::splat(art_size));
    mix_art(app, ui, th, art_rect, mix, 16.0, 0.0);

    let info_x = x + info_x_rel;
    let mut iy = y + info_top_rel;
    draw_top_text(
        ui,
        Rect::from_min_size(pos2(info_x, iy), vec2(info_w, cat_h)),
        &category,
        11.0,
        th.text_dim,
        Align::Min,
        true,
        true,
    );
    iy += cat_h + 8.0;
    flow_text_wrap(ui, info_x, iy, &title, title_size, true, th.text, info_w);
    iy += title_h + 8.0;
    if !subtitle.is_empty() {
        flow_text_wrap(ui, info_x, iy, &subtitle, 15.0, false, th.text_dim, info_w);
        iy += sub_h + 8.0;
    }
    draw_top_text(
        ui,
        Rect::from_min_size(pos2(info_x, iy), vec2(info_w, meta_h)),
        &meta,
        14.0,
        th.text_dim,
        Align::Min,
        false,
        true,
    );
    iy += meta_h + 8.0;
    let key_prefix = format!("made:detail:actions:{}", mix.id);
    let (_, clicked) = styled_action_flow(
        app,
        ui,
        th,
        &key_prefix,
        pos2(info_x, iy),
        info_w,
        38.0,
        &specs,
    );
    if let Some(idx) = clicked {
        match idx {
            0 => {
                if !mix.songs.is_empty() {
                    app.play_list(&mix.songs, 0, false);
                }
            }
            1 => {
                if !mix.songs.is_empty() {
                    app.play_list(&mix.songs, 0, true);
                }
            }
            2 => app.regenerate_mixes(),
            _ => {}
        }
    }
    y += hero_h + 20.0;
    if mix.songs.is_empty() {
        let max_w = w.min(760.0).max(60.0);
        let h = draw_empty_msg(ui, x, y, max_w, "This mix has no songs.", th);
        y += h;
    } else {
        let table_key = format!("mix:{}", mix.id);
        let h = song_table_block(
            app,
            ui,
            th,
            pos2(x, y),
            w,
            &mix.songs,
            true,
            false,
            false,
            &table_key,
        );
        y += h;
    }
    y - origin.y
}

fn draw_made(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme, sc: f32) {
    let snap = made_snapshot(ui.ctx(), app);
    let mixes = &snap.mixes;
    let mixes_ready = app.mixes_ready;
    let mixes_loading = app.mixes_loading;
    let songs_loaded = app.songs_loaded;
    let selected_nonempty = !app.ui.selected_mix_id.is_empty();
    let sel_idx = if !selected_nonempty || !mixes_ready {
        None
    } else {
        mixes.iter().position(|m| m.id == app.ui.selected_mix_id)
    };
    if selected_nonempty && sel_idx.is_none() {
        app.ui.selected_mix_id.clear();
    }
    let key = match sel_idx {
        Some(i) => format!("made:mix:{}", mixes[i].id),
        None => "made:list".to_string(),
    };
    page_scroll(ui, app, rect, 92.0 * sc, &key, |app, ui, w| {
        let origin = ui.cursor().min;
        let h = if let Some(i) = sel_idx {
            mix_detail_view(app, ui, th, origin, w, &mixes[i])
        } else {
            made_list_body(app, ui, th, origin, w, mixes, mixes_ready, mixes_loading, songs_loaded)
        };
        ui.add_space(h.max(0.0));
    });
}

// ---------------------------------------------------------------------------
// Wrapped
// ---------------------------------------------------------------------------

fn wrapped_month_name(month: i32) -> &'static str {
    const NAMES: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    if (1..=12).contains(&month) {
        NAMES[(month - 1) as usize]
    } else {
        ""
    }
}

fn wrapped_period_label(w: &WrappedState, kind_month: bool) -> String {
    if kind_month {
        let mn = i18n::t(wrapped_month_name(w.month));
        if !mn.is_empty() {
            if w.year > 0 {
                return format!("{} {}", mn, w.year);
            }
            return mn.to_string();
        }
    }
    if w.year > 0 {
        format!("{}", w.year)
    } else {
        "—".to_string()
    }
}

fn wrapped_listening_time(minutes: i32) -> String {
    let m = minutes.max(0);
    if m < 60 {
        i18n::tf("{} min", &[&m.to_string()])
    } else {
        let h = (m / 60).to_string();
        let rem = m % 60;
        if rem == 0 {
            i18n::tf("{} h", &[&h])
        } else {
            i18n::tf("{} h {} min", &[&h, &rem.to_string()])
        }
    }
}

fn wrapped_row_separator(painter: &Painter, inner_x: f32, inner_w: f32, y: f32, th: &Theme) {
    painter.rect_filled(
        Rect::from_min_max(
            pos2(inner_x + 8.0, y - 1.0),
            pos2(inner_x + inner_w - 8.0, y),
        ),
        0.0,
        theme::surface_alpha(th, 0x08),
    );
}

fn wrapped_seg_buttons(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    x: f32,
    y: f32,
    btn_h: f32,
    kind_month: bool,
) -> (f32, bool) {
    let year_w = 78.0;
    let month_w = 86.0;
    let seg_gap = 4.0;
    let mut changed = false;
    let year_rect = Rect::from_min_size(pos2(x, y), vec2(year_w, btn_h));
    if styled_button(
        app,
        ui,
        th,
        year_rect,
        "wrapped:period:year",
        "Year",
        None,
        0.0,
        !kind_month,
        kind_month,
        false,
        13.0,
    ) {
        app.set_wrapped_kind("year");
        changed = true;
    }
    let month_rect =
        Rect::from_min_size(pos2(year_rect.right() + seg_gap, y), vec2(month_w, btn_h));
    if styled_button(
        app,
        ui,
        th,
        month_rect,
        "wrapped:period:month",
        "Month",
        None,
        0.0,
        kind_month,
        !kind_month,
        false,
        13.0,
    ) {
        app.set_wrapped_kind("month");
        changed = true;
    }
    (month_rect.right(), changed)
}

fn wrapped_controls(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    kind_month: bool,
    label: &str,
) -> f32 {
    let wide = w >= 680.0;
    let h = if wide { 64.0 } else { 112.0 };
    let panel = Rect::from_min_size(origin, vec2(w, h));
    theme::glass_panel(ui.painter(), panel, 16.0, th);
    let pad = 16.0;
    let btn_h = 34.0;
    let nav_w = 32.0;
    let cur_w = if wide { 124.0 } else { 116.0 };
    let cur_label = if kind_month {
        "This month"
    } else {
        "This year"
    };
    let mut changed = false;
    if wide {
        let by = panel.top() + (h - btn_h) / 2.0;
        let seg_x = panel.left() + pad;
        let (seg_end, seg_changed) = wrapped_seg_buttons(app, ui, th, seg_x, by, btn_h, kind_month);
        changed |= seg_changed;
        let cur_x = panel.right() - pad - cur_w;
        let cur_rect = Rect::from_min_size(pos2(cur_x, by), vec2(cur_w, btn_h));
        if styled_button(
            app,
            ui,
            th,
            cur_rect,
            "wrapped:current",
            cur_label,
            None,
            0.0,
            false,
            true,
            false,
            13.0,
        ) {
            app.reset_wrapped_period();
            changed = true;
        }
        let prev_x = seg_end + 16.0;
        let prev_rect = Rect::from_min_size(pos2(prev_x, by), vec2(nav_w, btn_h));
        if styled_button(
            app,
            ui,
            th,
            prev_rect,
            "wrapped:prev",
            "",
            Some("chevron-left"),
            15.0,
            false,
            true,
            false,
            13.0,
        ) {
            app.shift_wrapped_period(-1);
            changed = true;
        }
        let next_x = cur_x - 12.0 - nav_w;
        let next_rect = Rect::from_min_size(pos2(next_x, by), vec2(nav_w, btn_h));
        if styled_button(
            app,
            ui,
            th,
            next_rect,
            "wrapped:next",
            "",
            Some("chevron-right"),
            15.0,
            false,
            true,
            false,
            13.0,
        ) {
            app.shift_wrapped_period(1);
            changed = true;
        }
        let label_x = prev_x + nav_w + 8.0;
        let label_w = (next_x - 8.0 - label_x).max(20.0);
        draw_row_heading(
            ui,
            Rect::from_min_size(pos2(label_x, by), vec2(label_w, btn_h)),
            label,
            24.0,
            th.text,
            Align::Center,
            true,
        );
    } else {
        let y1 = panel.top() + 12.0;
        let seg_x = panel.left() + pad;
        let (_seg_end, seg_changed) =
            wrapped_seg_buttons(app, ui, th, seg_x, y1, btn_h, kind_month);
        changed |= seg_changed;
        let cur_x = panel.right() - pad - cur_w;
        let cur_rect = Rect::from_min_size(pos2(cur_x, y1), vec2(cur_w, btn_h));
        if styled_button(
            app,
            ui,
            th,
            cur_rect,
            "wrapped:current",
            cur_label,
            None,
            0.0,
            false,
            true,
            false,
            13.0,
        ) {
            app.reset_wrapped_period();
            changed = true;
        }
        let y2 = panel.top() + 62.0;
        let prev_rect = Rect::from_min_size(pos2(panel.left() + pad, y2), vec2(nav_w, btn_h));
        if styled_button(
            app,
            ui,
            th,
            prev_rect,
            "wrapped:prev",
            "",
            Some("chevron-left"),
            15.0,
            false,
            true,
            false,
            13.0,
        ) {
            app.shift_wrapped_period(-1);
            changed = true;
        }
        let next_x = panel.right() - pad - nav_w;
        let next_rect = Rect::from_min_size(pos2(next_x, y2), vec2(nav_w, btn_h));
        if styled_button(
            app,
            ui,
            th,
            next_rect,
            "wrapped:next",
            "",
            Some("chevron-right"),
            15.0,
            false,
            true,
            false,
            13.0,
        ) {
            app.shift_wrapped_period(1);
            changed = true;
        }
        let label_x = panel.left() + pad + nav_w + 8.0;
        let label_w = (panel.right() - pad - nav_w - 8.0 - label_x).max(20.0);
        draw_row_heading(
            ui,
            Rect::from_min_size(pos2(label_x, y2), vec2(label_w, btn_h)),
            label,
            24.0,
            th.text,
            Align::Center,
            true,
        );
    }
    let _ = changed;
    h
}

/// `label` is static UI copy and is translated; `value` (artist/genre data)
/// is rendered verbatim.
fn wrapped_draw_fav(ui: &Ui, th: &Theme, x: f32, y: f32, cw: f32, label: &str, value: &str) {
    let label = i18n::t(label);
    let cw = cw.max(40.0);
    draw_row_text(
        ui,
        Rect::from_min_size(pos2(x, y), vec2(cw, 16.0)),
        &label.to_uppercase(),
        10.0,
        th.muted,
        Align::Min,
        true,
        false,
    );
    draw_row_text(
        ui,
        Rect::from_min_size(pos2(x, y + 16.0), vec2(cw, 26.0)),
        value,
        15.0,
        th.text,
        Align::Min,
        false,
        true,
    );
}

fn wrapped_hero_panel(ui: &Ui, th: &Theme, origin: Pos2, w: f32, wrapped: &WrappedState) -> f32 {
    let wide = w >= 680.0;
    let h = if wide { 160.0 } else { 208.0 };
    let panel = Rect::from_min_size(origin, vec2(w, h));
    theme::glass_panel(ui.painter(), panel, 16.0, th);
    let pad = 24.0;
    draw_row_text(
        ui,
        Rect::from_min_max(
            pos2(panel.left() + pad, panel.top() + 18.0),
            pos2(panel.right() - pad, panel.top() + 34.0),
        ),
        &i18n::t("Your listening personality").to_uppercase(),
        11.0,
        th.muted,
        Align::Min,
        true,
        false,
    );
    let personality = if wrapped.personality.trim().is_empty() {
        i18n::t("The Explorer")
    } else {
        i18n::t(wrapped.personality.trim())
    };
    let max_w = (w - 2.0 * pad).max(10.0);
    let lines = flow_text_wrap(
        ui,
        panel.left() + pad,
        panel.top() + 36.0,
        personality,
        44.0,
        true,
        th.text,
        max_w,
    );
    let y_fav = panel.top() + 36.0 + lines as f32 * vavin_line_h(44.0) + 8.0;
    let fav_genre_raw = wrapped.favorite_genre.trim();
    let fav_genre = if fav_genre_raw.is_empty() {
        "—"
    } else {
        fav_genre_raw
    };
    let fav_artist_raw = wrapped.favorite_artist.trim();
    let fav_artist = if fav_artist_raw.is_empty() {
        "—"
    } else {
        fav_artist_raw
    };
    if wide {
        let gap = 24.0;
        let half = ((w - 2.0 * pad - gap) / 2.0).max(40.0);
        wrapped_draw_fav(
            ui,
            th,
            panel.left() + pad,
            y_fav,
            half,
            i18n::t("Favorite genre"),
            fav_genre,
        );
        wrapped_draw_fav(
            ui,
            th,
            panel.left() + pad + half + gap,
            y_fav,
            half,
            i18n::t("Favorite artist"),
            fav_artist,
        );
    } else {
        let cw = (w - 2.0 * pad).max(40.0);
        wrapped_draw_fav(
            ui,
            th,
            panel.left() + pad,
            y_fav,
            cw,
            i18n::t("Favorite genre"),
            fav_genre,
        );
        wrapped_draw_fav(
            ui,
            th,
            panel.left() + pad,
            y_fav + 56.0,
            cw,
            i18n::t("Favorite artist"),
            fav_artist,
        );
    }
    h
}

/// `items` labels are static UI copy and are translated; values are verbatim.
fn wrapped_stats_tiles(ui: &Ui, th: &Theme, origin: Pos2, w: f32, items: &[(&str, String)]) -> f32 {
    let cols = if w < 620.0 { 2usize } else { 3usize };
    let gap = 12.0f32;
    let tile_w = ((w - gap * (cols as f32 - 1.0)) / cols as f32).max(1.0);
    let tile_h = 86.0f32;
    let rows = (items.len() + cols - 1) / cols;
    let total_h = rows as f32 * tile_h + rows.saturating_sub(1) as f32 * gap;
    let painter = ui.painter().clone();
    for (i, (label, value)) in items.iter().enumerate() {
        let x = (i % cols) as f32 * (tile_w + gap);
        let y = (i / cols) as f32 * (tile_h + gap);
        let tile = Rect::from_min_size(pos2(origin.x + x, origin.y + y), vec2(tile_w, tile_h));
        // Use the theme's glass panel instead of a fixed dark gradient so the
        // tiles stay legible and consistent in both light and dark themes.
        theme::glass_panel(&painter, tile, 14.0, th);
        let pad = 16.0;
        draw_row_text(
            ui,
            Rect::from_min_max(
                pos2(tile.left() + pad, tile.top() + 12.0),
                pos2(tile.right() - pad, tile.top() + 32.0),
            ),
            i18n::t(label),
            12.0,
            th.muted,
            Align::Min,
            false,
            true,
        );
        draw_row_heading(
            ui,
            Rect::from_min_max(
                pos2(tile.left() + pad, tile.top() + 32.0),
                pos2(tile.right() - pad, tile.bottom() - 10.0),
            ),
            value,
            28.0,
            th.text,
            Align::Min,
            true,
        );
    }
    total_h
}

fn wrapped_top_songs_panel(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    items: &[WrappedSong],
    key_prefix: &str,
) -> f32 {
    let n = items.len();
    if n == 0 {
        return 0.0;
    }
    let pad = 6.0;
    let row_h = 46.0;
    let h = pad * 2.0 + n as f32 * row_h;
    let panel = Rect::from_min_size(origin, vec2(w, h));
    theme::glass_panel(ui.painter(), panel, 14.0, th);
    let ix = panel.left() + pad;
    let iw = w - 2.0 * pad;
    let painter = ui.painter().clone();
    let mut clicked_idx: Option<usize> = None;
    for (idx, item) in items.iter().enumerate() {
        let row_top = panel.top() + pad + idx as f32 * row_h;
        let row = Rect::from_min_size(pos2(ix, row_top), vec2(iw, row_h));
        let key = format!("{}:song:{}:{}", key_prefix, idx, item.id);
        let resp = ui.interact(
            row,
            ui.make_persistent_id(("wrapped_song_row", &key)),
            Sense::click(),
        );
        let hovered = resp.hovered() || pointer_in(ui, row);
        let hover_t = theme::animate_hover(ui.ctx(), resp.id, hovered);
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if hover_t > 0.001 {
            theme::fill_rrect(&painter, row, 8.0, theme::hover_alpha(th, (0x0C as f32 * hover_t).round() as u8));
        }
        let rank_w = 40.0;
        let time_w = 56.0;
        let plays_w = 88.0;
        let right = row.right() - 12.0;
        let time_x = right - time_w;
        let plays_x = time_x - plays_w;
        let content_x = ix + rank_w;
        let content_right = (plays_x - 8.0).max(content_x + 60.0);
        let artist_w = (content_right - content_x) * 40.0 / 100.0;
        let title_right = (content_right - artist_w).max(content_x + 50.0);
        let artist_x = title_right + 8.0;
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(ix + 12.0, row_top), pos2(ix + rank_w, row_top + row_h)),
            &format!("{}", idx + 1),
            12.0,
            th.muted,
            Align::Min,
            false,
            false,
        );
        let title = if item.name.trim().is_empty() {
            i18n::t("Unknown title")
        } else {
            item.name.trim()
        };
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(content_x, row_top), pos2(title_right, row_top + row_h)),
            title,
            14.0,
            th.text,
            Align::Min,
            false,
            true,
        );
        let artist = if item.artist.trim().is_empty() {
            i18n::t("Unknown artist")
        } else {
            item.artist.trim()
        };
        if artist_x < content_right - 20.0 {
            draw_row_text(
                ui,
                Rect::from_min_max(
                    pos2(artist_x, row_top),
                    pos2(content_right, row_top + row_h),
                ),
                artist,
                13.0,
                th.text_dim,
                Align::Min,
                false,
                true,
            );
        }
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(plays_x, row_top), pos2(time_x - 8.0, row_top + row_h)),
            &i18n::tf("{} plays", &[&item.plays.to_string()]),
            12.0,
            th.text_dim,
            Align::Max,
            false,
            true,
        );
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(time_x, row_top), pos2(right, row_top + row_h)),
            &format_duration(item.seconds as i64),
            12.0,
            th.text_dim,
            Align::Max,
            false,
            true,
        );
        if idx + 1 < n {
            wrapped_row_separator(&painter, ix, iw, row_top + row_h, th);
        }
        if resp.clicked() {
            clicked_idx = Some(idx);
        }
    }
    if let Some(idx) = clicked_idx {
        let songs: Vec<Song> = items
            .iter()
            .map(|item| {
                if !item.id.is_empty() {
                    if let Some(found) = app.library_songs.iter().find(|s| s.id == item.id) {
                        return found.clone();
                    }
                }
                Song {
                    id: item.id.clone(),
                    title: item.name.clone(),
                    artist: item.artist.clone(),
                    artist_id: item.artist_id.clone(),
                    cover_art: item.cover_art.clone(),
                    ..Default::default()
                }
            })
            .collect();
        if idx < songs.len() {
            app.play_list(&songs, idx, false);
        }
    }
    h
}

fn wrapped_top_artists_panel(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    items: &[WrappedArtist],
    key_prefix: &str,
) -> f32 {
    let n = items.len();
    if n == 0 {
        return 0.0;
    }
    let pad = 6.0;
    let row_h = 54.0;
    let h = pad * 2.0 + n as f32 * row_h;
    let panel = Rect::from_min_size(origin, vec2(w, h));
    theme::glass_panel(ui.painter(), panel, 14.0, th);
    let ix = panel.left() + pad;
    let iw = w - 2.0 * pad;
    let painter = ui.painter().clone();
    let mut clicked: Option<Artist> = None;
    for (idx, item) in items.iter().enumerate() {
        let row_top = panel.top() + pad + idx as f32 * row_h;
        let row = Rect::from_min_size(pos2(ix, row_top), vec2(iw, row_h));
        let key = format!("{}:artist:{}:{}", key_prefix, idx, item.id);
        let resp = ui.interact(
            row,
            ui.make_persistent_id(("wrapped_artist_row", &key)),
            Sense::click(),
        );
        let hovered = resp.hovered() || pointer_in(ui, row);
        let hover_t = theme::animate_hover(ui.ctx(), resp.id, hovered);
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if hover_t > 0.001 {
            theme::fill_rrect(&painter, row, 8.0, theme::hover_alpha(th, (0x0C as f32 * hover_t).round() as u8));
        }
        let rank_w = 40.0;
        let cover_size = 36.0;
        let cover_x = rank_w;
        let cover_y = (row_h - cover_size) / 2.0;
        let name: &str = if item.name.trim().is_empty() {
            i18n::t("Unknown artist")
        } else {
            item.name.trim()
        };
        let cover_key: &str = if item.id.is_empty() { name } else { item.id.as_str() };
        let cover_id: &str = if item.cover_art.is_empty() { cover_key } else { item.cover_art.as_str() };
        let cover_rect = Rect::from_min_size(
            pos2(ix + cover_x, row_top + cover_y),
            Vec2::splat(cover_size),
        );
        widgets::paint_cover(
            ui,
            &mut app.images,
            cover_rect,
            name,
            cover_key,
            cover_id,
            18.0,
            if hovered { 1.0 } else { 0.0 },
        );
        let time_w = 56.0;
        let plays_w = 88.0;
        let right = row.right() - 12.0;
        let time_x = right - time_w;
        let plays_x = time_x - plays_w;
        let name_x = ix + cover_x + cover_size + 12.0;
        let name_right = (plays_x - 8.0).max(name_x + 30.0);
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(ix + 12.0, row_top), pos2(ix + rank_w, row_top + row_h)),
            &format!("{}", idx + 1),
            12.0,
            th.muted,
            Align::Min,
            false,
            false,
        );
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(name_x, row_top), pos2(name_right, row_top + row_h)),
            name,
            14.0,
            th.text,
            Align::Min,
            false,
            true,
        );
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(plays_x, row_top), pos2(time_x - 8.0, row_top + row_h)),
            &i18n::tf("{} plays", &[&item.plays.to_string()]),
            12.0,
            th.text_dim,
            Align::Max,
            false,
            true,
        );
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(time_x, row_top), pos2(right, row_top + row_h)),
            &format_duration(item.seconds as i64),
            12.0,
            th.text_dim,
            Align::Max,
            false,
            true,
        );
        if idx + 1 < n {
            wrapped_row_separator(&painter, ix, iw, row_top + row_h, th);
        }
        if resp.clicked() {
            clicked = Some(Artist {
                id: item.id.clone(),
                name: item.name.clone(),
                cover_art: item.cover_art.clone(),
                ..Default::default()
            });
        }
    }
    if let Some(artist) = clicked {
        app.open_artist(artist);
    }
    h
}

fn wrapped_top_albums_panel(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    items: &[WrappedAlbum],
    key_prefix: &str,
) -> f32 {
    let n = items.len();
    if n == 0 {
        return 0.0;
    }
    let pad = 6.0;
    let row_h = 56.0;
    let h = pad * 2.0 + n as f32 * row_h;
    let panel = Rect::from_min_size(origin, vec2(w, h));
    theme::glass_panel(ui.painter(), panel, 14.0, th);
    let ix = panel.left() + pad;
    let iw = w - 2.0 * pad;
    let painter = ui.painter().clone();
    let mut clicked: Option<Album> = None;
    for (idx, item) in items.iter().enumerate() {
        let row_top = panel.top() + pad + idx as f32 * row_h;
        let row = Rect::from_min_size(pos2(ix, row_top), vec2(iw, row_h));
        let key = format!("{}:album:{}:{}", key_prefix, idx, item.id);
        let resp = ui.interact(
            row,
            ui.make_persistent_id(("wrapped_album_row", &key)),
            Sense::click(),
        );
        let hovered = resp.hovered() || pointer_in(ui, row);
        let hover_t = theme::animate_hover(ui.ctx(), resp.id, hovered);
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if hover_t > 0.001 {
            theme::fill_rrect(&painter, row, 8.0, theme::hover_alpha(th, (0x0C as f32 * hover_t).round() as u8));
        }
        let rank_w = 40.0;
        let cover_size = 38.0;
        let cover_x = rank_w;
        let cover_y = (row_h - cover_size) / 2.0;
        let name: &str = if item.name.trim().is_empty() {
            i18n::t("Unknown album")
        } else {
            item.name.trim()
        };
        let artist: &str = if item.artist.trim().is_empty() {
            i18n::t("Unknown artist")
        } else {
            item.artist.trim()
        };
        let cover_key: &str = if item.id.is_empty() { name } else { item.id.as_str() };
        let cover_id: &str = if item.cover_art.is_empty() { cover_key } else { item.cover_art.as_str() };
        let cover_rect = Rect::from_min_size(
            pos2(ix + cover_x, row_top + cover_y),
            Vec2::splat(cover_size),
        );
        widgets::paint_cover(
            ui,
            &mut app.images,
            cover_rect,
            name,
            cover_key,
            cover_id,
            5.0,
            if hovered { 1.0 } else { 0.0 },
        );
        let time_w = 56.0;
        let plays_w = 88.0;
        let right = row.right() - 12.0;
        let time_x = right - time_w;
        let plays_x = time_x - plays_w;
        let text_x = ix + cover_x + cover_size + 12.0;
        let text_right = (plays_x - 8.0).max(text_x + 30.0);
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(ix + 12.0, row_top), pos2(ix + rank_w, row_top + row_h)),
            &format!("{}", idx + 1),
            12.0,
            th.muted,
            Align::Min,
            false,
            false,
        );
        draw_row_text(
            ui,
            Rect::from_min_max(
                pos2(text_x, row_top + row_h / 2.0 - 22.0),
                pos2(text_right, row_top + row_h / 2.0 - 1.0),
            ),
            name,
            14.0,
            th.text,
            Align::Min,
            false,
            true,
        );
        draw_row_text(
            ui,
            Rect::from_min_max(
                pos2(text_x, row_top + row_h / 2.0 + 1.0),
                pos2(text_right, row_top + row_h / 2.0 + 22.0),
            ),
            artist,
            12.0,
            th.text_dim,
            Align::Min,
            false,
            true,
        );
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(plays_x, row_top), pos2(time_x - 8.0, row_top + row_h)),
            &i18n::tf("{} plays", &[&item.plays.to_string()]),
            12.0,
            th.text_dim,
            Align::Max,
            false,
            true,
        );
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(time_x, row_top), pos2(right, row_top + row_h)),
            &format_duration(item.seconds as i64),
            12.0,
            th.text_dim,
            Align::Max,
            false,
            true,
        );
        if idx + 1 < n {
            wrapped_row_separator(&painter, ix, iw, row_top + row_h, th);
        }
        if resp.clicked() {
            clicked = Some(Album {
                id: item.id.clone(),
                name: item.name.clone(),
                artist: item.artist.clone(),
                artist_id: item.artist_id.clone(),
                cover_art: item.cover_art.clone(),
                ..Default::default()
            });
        }
    }
    if let Some(album) = clicked {
        app.open_album(album);
    }
    h
}

fn wrapped_top_genres_panel(
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    items: &[WrappedGenre],
) -> f32 {
    let n = items.len();
    if n == 0 {
        return 0.0;
    }
    let pad = 6.0;
    let row_h = 42.0;
    let h = pad * 2.0 + n as f32 * row_h;
    let panel = Rect::from_min_size(origin, vec2(w, h));
    theme::glass_panel(ui.painter(), panel, 14.0, th);
    let ix = panel.left() + pad;
    let iw = w - 2.0 * pad;
    let painter = ui.painter().clone();
    for (idx, item) in items.iter().enumerate() {
        let row_top = panel.top() + pad + idx as f32 * row_h;
        let rank_w = 40.0;
        let time_w = 56.0;
        let plays_w = 88.0;
        let right = panel.left() + pad + iw - 12.0;
        let time_x = right - time_w;
        let plays_x = time_x - plays_w;
        let name_x = ix + rank_w;
        let name_right = (plays_x - 8.0).max(name_x + 30.0);
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(ix + 12.0, row_top), pos2(ix + rank_w, row_top + row_h)),
            &format!("{}", idx + 1),
            12.0,
            th.muted,
            Align::Min,
            false,
            false,
        );
        let name = if item.name.trim().is_empty() {
            i18n::t("Unknown genre")
        } else {
            item.name.trim()
        };
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(name_x, row_top), pos2(name_right, row_top + row_h)),
            name,
            14.0,
            th.text,
            Align::Min,
            false,
            true,
        );
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(plays_x, row_top), pos2(time_x - 8.0, row_top + row_h)),
            &i18n::tf("{} plays", &[&item.plays.to_string()]),
            12.0,
            th.text_dim,
            Align::Max,
            false,
            true,
        );
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(time_x, row_top), pos2(right, row_top + row_h)),
            &format_duration(item.seconds as i64),
            12.0,
            th.text_dim,
            Align::Max,
            false,
            true,
        );
        if idx + 1 < n {
            wrapped_row_separator(&painter, ix, iw, row_top + row_h, th);
        }
    }
    h
}

fn wrapped_empty_card(ui: &mut Ui, th: &Theme, origin: Pos2, w: f32) -> f32 {
    let h = 128.0;
    let rect = Rect::from_min_size(origin, vec2(w, h));
    theme::glass_panel(ui.painter(), rect, 16.0, th);
    let pad = 24.0;
    draw_top_text(
        ui,
        Rect::from_min_max(
            pos2(rect.left() + pad, rect.top() + 28.0),
            pos2(rect.right() - pad, rect.top() + 54.0),
        ),
        i18n::t("No listening history for this period yet."),
        18.0,
        th.text,
        Align::Min,
        true,
        false,
    );
    widgets::paint_text_wrapped(
        ui,
        Rect::from_min_max(
            pos2(rect.left() + pad, rect.top() + 62.0),
            pos2(rect.right() - pad, rect.bottom() - 18.0),
        ),
        i18n::t("Play some music and come back later."),
        widgets::font(14.0),
        th.text_dim,
        Align2::LEFT_TOP,
    );
    h
}

fn draw_wrapped(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme, sc: f32) {
    let wrapped = wrapped_snapshot(ui.ctx(), app);
    page_scroll(ui, app, rect, 92.0 * sc, "wrapped", |app, ui, w| {
        let wv = wrapped.as_ref();
        let state = &wv.state;
        let x = ui.cursor().min.x;
        let start_y = ui.cursor().min.y;
        let mut y = start_y;
        let kind_month = state.kind == "month";
        let subtitle = if kind_month {
            i18n::t("Your listening month in review")
        } else {
            i18n::t("Your listening year in review")
        };
        let header_h = draw_page_header(ui, x, y, w, "Wrapped", subtitle, th);
        y += header_h + 16.0;
        let label = wrapped_period_label(state, kind_month);
        let controls_h = wrapped_controls(app, ui, th, pos2(x, y), w, kind_month, &label);
        y += controls_h + 16.0;
        let has_data = state.has_data
            || state.total_plays > 0
            || !state.top_songs_detail.is_empty()
            || !state.top_songs.is_empty()
            || !state.top_artists_detail.is_empty()
            || !state.top_artists.is_empty()
            || !state.top_albums_detail.is_empty()
            || !state.top_albums.is_empty()
            || !state.top_genres_detail.is_empty()
            || !state.top_genres.is_empty();
        if !has_data {
            let h = wrapped_empty_card(ui, th, pos2(x, y), w);
            y += h;
            ui.add_space((y - start_y).max(0.0));
            return;
        }
        let hero_h = wrapped_hero_panel(ui, th, pos2(x, y), w, state);
        y += hero_h + 16.0;
        let minutes = if state.total_minutes <= 0 && state.total_duration_seconds > 0 {
            state.total_duration_seconds / 60
        } else {
            state.total_minutes
        };
        let stats_items: [(&str, String); 6] = [
            ("Total plays", format!("{}", state.total_plays)),
            ("Listening time", wrapped_listening_time(minutes)),
            ("Unique songs", format!("{}", state.unique_songs)),
            ("Unique artists", format!("{}", state.unique_artists)),
            ("Unique albums", format!("{}", state.unique_albums)),
            ("Unique genres", format!("{}", state.unique_genres)),
        ];
        let stats_h = wrapped_stats_tiles(ui, th, pos2(x, y), w, &stats_items);
        y += stats_h;

        let key_prefix = format!(
            "wrapped:{}:{}:{}",
            state.kind, state.year, state.month
        );
        let songs_list = &wv.songs;
        let artists_list = &wv.artists;
        let albums_list = &wv.albums;
        let genres_list = &wv.genres;
        if !songs_list.is_empty() {
            y += 16.0;
            let title_h = vavin_line_h(52.0);
            draw_top_heading(
                ui,
                Rect::from_min_size(pos2(x, y), vec2(w.max(10.0), title_h.max(1.0))),
                i18n::t("Top songs"),
                52.0,
                th.text,
                Align::Min,
            );
            y += title_h + 16.0;
            let h = wrapped_top_songs_panel(app, ui, th, pos2(x, y), w, songs_list, &key_prefix);
            y += h;
        }
        if !artists_list.is_empty() {
            y += 16.0;
            let title_h = vavin_line_h(52.0);
            draw_top_heading(
                ui,
                Rect::from_min_size(pos2(x, y), vec2(w.max(10.0), title_h.max(1.0))),
                i18n::t("Top artists"),
                52.0,
                th.text,
                Align::Min,
            );
            y += title_h + 16.0;
            let h =
                wrapped_top_artists_panel(app, ui, th, pos2(x, y), w, artists_list, &key_prefix);
            y += h;
        }
        if !albums_list.is_empty() {
            y += 16.0;
            let title_h = vavin_line_h(52.0);
            draw_top_heading(
                ui,
                Rect::from_min_size(pos2(x, y), vec2(w.max(10.0), title_h.max(1.0))),
                i18n::t("Top albums"),
                52.0,
                th.text,
                Align::Min,
            );
            y += title_h + 16.0;
            let h = wrapped_top_albums_panel(app, ui, th, pos2(x, y), w, albums_list, &key_prefix);
            y += h;
        }
        if !genres_list.is_empty() {
            y += 16.0;
            let title_h = vavin_line_h(52.0);
            draw_top_heading(
                ui,
                Rect::from_min_size(pos2(x, y), vec2(w.max(10.0), title_h.max(1.0))),
                i18n::t("Top genres"),
                52.0,
                th.text,
                Align::Min,
            );
            y += title_h + 16.0;
            let h = wrapped_top_genres_panel(ui, th, pos2(x, y), w, genres_list);
            y += h;
        }
        ui.add_space((y - start_y).max(0.0));
    });
}

// ---------------------------------------------------------------------------
// Radar
// ---------------------------------------------------------------------------

fn radar_type_label(kind: &str) -> &'static str {
    i18n::t(match kind.trim().to_lowercase().as_str() {
        "single" => "Single",
        "ep" => "EP",
        "compile" => "Compilation",
        _ => "Album",
    })
}

fn radar_date_label(released: &str, with_year: bool) -> String {
    let raw = released.trim();
    let parts: Vec<&str> = raw.split('-').collect();
    if parts.len() >= 3 {
        if let (Ok(y), Ok(m), Ok(d)) = (
            parts[0].parse::<i32>(),
            parts[1].parse::<i32>(),
            parts[2].parse::<i32>(),
        ) {
            let mn = i18n::t(wrapped_month_name(m));
            if !mn.is_empty() {
                if with_year {
                    return format!("{} {} {}", d, mn, y);
                }
                return format!("{} {}", d, mn);
            }
        }
    }
    raw.to_string()
}

fn radar_byline(release: &RadarRelease) -> String {
    release.artist_name.trim().to_string()
}

fn radar_cover_url(release: &RadarRelease) -> String {
    let raw = release.cover.trim();
    if raw.is_empty() || raw.contains("/cover//") {
        return String::new();
    }
    raw.replace("/250x250-", "/1000x1000-")
}

fn radar_details_line(release: &RadarRelease) -> String {
    let mut parts = vec![
        radar_byline(release),
        radar_type_label(&release.kind).to_string(),
        radar_date_label(&release.released, false),
    ];
    if release.lacking > 0 {
        parts.push(i18n::nto_get(release.lacking.max(0) as usize));
    }
    parts.join(" · ")
}

fn radar_meta_line(release: &RadarRelease, tracks: &[RadarTrack]) -> String {
    let mut parts = vec![
        radar_type_label(&release.kind).to_string(),
        radar_date_label(&release.released, true),
    ];
    if !tracks.is_empty() {
        parts.push(songs_label(tracks.len()));
        let seconds: i64 = tracks.iter().map(|t| t.duration.max(0) as i64).sum();
        if seconds > 0 {
            let mins = (seconds / 60).max(1);
            parts.push(i18n::tf("{} min", &[&mins.to_string()]));
        }
    }
    if release.lacking > 0 {
        parts.push(i18n::nto_get(release.lacking.max(0) as usize));
    }
    parts.join(" · ")
}

fn radar_held(app: &App, release: &RadarRelease) -> bool {
    let has_library = release.in_library || app.radar_in_library.contains(&release.id);
    has_library && release.lacking <= 0
}

fn radar_preview_ok(preview: &str) -> bool {
    let p = preview.trim();
    !p.is_empty() && (p.starts_with("http://") || p.starts_with("https://"))
}

fn radar_track_song(release: &RadarRelease, track: &RadarTrack) -> Song {
    let artist = if track.artist.trim().is_empty() {
        release.artist_name.clone()
    } else {
        track.artist.trim().to_string()
    };
    Song {
        id: format!("radar:{}", track.id),
        title: track.title.clone(),
        artist,
        album: release.title.clone(),
        duration: track.duration,
        preview_url: track.preview.clone(),
        ..Default::default()
    }
}

fn radar_is_by(release: &RadarRelease, name: &str) -> bool {
    let n = name.trim().to_lowercase();
    if n.is_empty() {
        return false;
    }
    let rel = release.artist_name.trim().to_lowercase();
    if rel.is_empty() {
        return false;
    }
    if rel == n {
        return true;
    }
    rel.split(|c| c == ',' || c == '&')
        .any(|part| part.trim() == n)
}

fn releases_label(n: usize) -> String {
    i18n::nreleases(n)
}

fn draw_radar_trail_check(ui: &Ui, trail: Rect, color: Color32) {
    let size = 22.0f32.min(trail.width()).min(trail.height());
    if size <= 0.0 {
        return;
    }
    let x = trail.left() + (trail.width() - size) / 2.0;
    let y = trail.top() + (trail.height() - size) / 2.0;
    let r = Rect::from_min_size(pos2(x, y), Vec2::splat(size));
    let p0 = pos2(r.left() + r.width() * 0.20, r.top() + r.height() * 0.52);
    let p1 = pos2(r.left() + r.width() * 0.42, r.top() + r.height() * 0.78);
    let p2 = pos2(r.left() + r.width() * 0.82, r.top() + r.height() * 0.24);
    let w = (r.width() / 8.0).floor().max(2.0);
    let painter = ui.painter();
    painter.line_segment([p0, p1], egui::Stroke::new(w, color));
    painter.line_segment([p1, p2], egui::Stroke::new(w, color));
}

/// Static radar message card; `title` and `note` are UI copy and translated.
fn radar_message_card(
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    title: &str,
    note: &str,
) -> f32 {
    radar_message_card_raw(ui, th, origin, w, i18n::t(title), i18n::t(note))
}

/// Non-translating radar message card for dynamic notes such as artist names.
fn radar_message_card_raw(
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    title: &str,
    note: &str,
) -> f32 {
    let h = if w < 480.0 { 150.0 } else { 118.0 };
    let rect = Rect::from_min_size(origin, vec2(w, h));
    theme::glass_panel(ui.painter(), rect, 16.0, th);
    let pad = 22.0;
    draw_row_text(
        ui,
        Rect::from_min_max(
            pos2(rect.left() + pad, rect.top() + 20.0),
            pos2(rect.right() - pad, rect.top() + 48.0),
        ),
        title,
        17.0,
        th.text,
        Align::Min,
        true,
        true,
    );
    let note_w = (w - 2.0 * pad).max(120.0);
    widgets::paint_text_wrapped(
        ui,
        Rect::from_min_max(
            pos2(rect.left() + pad, rect.top() + 56.0),
            pos2(rect.left() + pad + note_w, rect.bottom() - 8.0),
        ),
        note,
        widgets::font(14.0),
        th.text_dim,
        Align2::LEFT_TOP,
    );
    h
}

fn radar_off_body(app: &mut App, ui: &mut Ui, th: &Theme, origin: Pos2, w: f32) -> f32 {
    let header_h = draw_page_header(
        ui,
        origin.x,
        origin.y,
        w,
        "Radar",
        i18n::t("New releases from your artists"),
        th,
    );
    let y = origin.y + header_h + 16.0;
    let narrow = w < 520.0;
    let h = if narrow { 184.0 } else { 136.0 };
    let rect = Rect::from_min_size(pos2(origin.x, y), vec2(w, h));
    theme::glass_panel(ui.painter(), rect, 16.0, th);
    let pad = 22.0;
    let icon_rect = Rect::from_min_size(
        pos2(rect.left() + pad, rect.top() + 22.0),
        Vec2::splat(18.0),
    );
    widgets::paint_icon(
        ui,
        &mut app.images,
        icon_rect,
        "radar",
        IconColor::Custom(th.text_dim),
    );
    draw_row_text(
        ui,
        Rect::from_min_max(
            pos2(rect.left() + pad + 30.0, rect.top() + 16.0),
            pos2(rect.right() - pad, rect.top() + 46.0),
        ),
        i18n::t("Radar is off"),
        18.0,
        th.text,
        Align::Min,
        true,
        false,
    );
    let mut note_w = w - 2.0 * pad;
    if !narrow {
        note_w = w - 2.0 * pad - 160.0;
    }
    note_w = note_w.max(120.0);
    widgets::paint_text_wrapped(
        ui,
        Rect::from_min_max(
            pos2(rect.left() + pad, rect.top() + 52.0),
            pos2(rect.left() + pad + note_w, rect.bottom() - 12.0),
        ),
        i18n::t("Turn it on in Settings → Release Radar to find new releases from your artists."),
        widgets::font(14.0),
        th.text_dim,
        Align2::LEFT_TOP,
    );
    let btn_w = 154.0;
    let btn_h = 36.0;
    let (btn_x, btn_y) = if narrow {
        (rect.left() + pad, rect.bottom() - pad - btn_h)
    } else {
        (rect.right() - pad - btn_w, rect.top() + 84.0)
    };
    let btn_rect = Rect::from_min_size(pos2(btn_x, btn_y), vec2(btn_w, btn_h));
    if styled_button(
        app,
        ui,
        th,
        btn_rect,
        "radar:open-settings",
        "Open Settings",
        None,
        0.0,
        false,
        false,
        false,
        14.0,
    ) {
        app.ui.settings_pane = "radar".to_string();
        app.open_settings();
    }
    header_h + 16.0 + h
}

fn radar_release_list_panel(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    releases: &[RadarRelease],
) -> f32 {
    let n = releases.len();
    if n == 0 {
        return 0.0;
    }
    let row_h = 66.0;
    let pad = 6.0;
    let h = pad * 2.0 + n as f32 * row_h;
    let panel = Rect::from_min_size(origin, vec2(w, h));
    theme::glass_panel(ui.painter(), panel, 16.0, th);
    let inner_w = w - 2.0 * pad;
    let ix = panel.left() + pad;
    let painter = ui.painter().clone();
    let mut clicked_id: Option<String> = None;
    for (idx, release) in releases.iter().enumerate() {
        let row_top = panel.top() + pad + idx as f32 * row_h;
        let row = Rect::from_min_size(pos2(ix, row_top), vec2(inner_w, row_h));
        let key = format!("radar:release:{}", release.id);
        let resp = ui.interact(
            row,
            ui.make_persistent_id(("radar_release_row", &key)),
            Sense::click(),
        );
        let hovered = resp.hovered() || pointer_in(ui, row);
        let hover = theme::animate_hover(ui.ctx(), resp.id, hovered);
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if hover > 0.001 {
            theme::fill_rrect(&painter, row, 10.0, theme::hover_alpha(th, (0x0C as f32 * hover).round() as u8));
        }
        let cover_size = 50.0;
        let cover_x = 8.0;
        let cover_y = (row_h - cover_size) / 2.0;
        let cover_rect = Rect::from_min_size(
            pos2(ix + cover_x, row_top + cover_y),
            Vec2::splat(cover_size),
        );
        let title = if release.title.trim().is_empty() {
            i18n::t("Unknown album").to_string()
        } else {
            release.title.trim().to_string()
        };
        let cover_url = radar_cover_url(release);
        widgets::paint_cover_url(
            ui,
            &mut app.images,
            cover_rect,
            &cover_url,
            &title,
            &release.id,
            6.0,
            hover,
        );
        let trailing_w = 34.0;
        let text_x = ix + cover_x + cover_size + 12.0;
        let text_right = (ix + inner_w - 12.0 - trailing_w).max(text_x + 40.0);
        let held = radar_held(app, release);
        let title_color = if hover > 0.001 {
            theme::lerp_color(th.text, th.accent, 0.25 * hover)
        } else {
            th.text
        };
        draw_row_text(
            ui,
            Rect::from_min_max(
                pos2(text_x, row_top + row_h / 2.0 - 23.0),
                pos2(text_right, row_top + row_h / 2.0 - 2.0),
            ),
            &title,
            15.0,
            title_color,
            Align::Min,
            true,
            true,
        );
        let details = radar_details_line(release);
        draw_row_text(
            ui,
            Rect::from_min_max(
                pos2(text_x, row_top + row_h / 2.0 + 1.0),
                pos2(text_right, row_top + row_h / 2.0 + 22.0),
            ),
            &details,
            13.0,
            th.text_dim,
            Align::Min,
            false,
            true,
        );
        let trail_x = ix + inner_w - trailing_w - 4.0;
        let trail_rect = Rect::from_min_size(pos2(trail_x, row_top), vec2(trailing_w, row_h));
        if held {
            draw_radar_trail_check(ui, trail_rect, th.accent);
        } else {
            widgets::paint_icon_centered(
                ui,
                &mut app.images,
                trail_rect,
                "play",
                15.0,
                IconColor::Custom(th.text_dim),
            );
        }
        if idx + 1 < n {
            wrapped_row_separator(&painter, ix, inner_w, row_top + row_h, th);
        }
        if resp.clicked() {
            clicked_id = Some(release.id.clone());
        }
    }
    if let Some(id) = clicked_id {
        app.ui.radar_release_id = id.clone();
        app.ensure_radar_tracks(&id);
        app.ui.scroll_to_top = true;
    }
    h
}

fn play_radar_previews(app: &mut App, shuffle: bool) {
    let mut songs: Vec<Song> = Vec::new();
    for release in &app.radar_releases {
        if let Some(tracks) = app.radar_track_lists.get(&release.id) {
            for track in tracks {
                if radar_preview_ok(&track.preview) {
                    songs.push(radar_track_song(release, track));
                }
            }
        }
    }
    if songs.is_empty() {
        app.set_note_error(i18n::t("No previews available yet."));
        return;
    }
    app.play_list(&songs, 0, shuffle);
}

fn radar_list_body(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    releases: &[RadarRelease],
) -> f32 {
    let disabled = app.radar_loading || !app.cfg.radar_enabled;
    let (header_h, refreshed) = page_header_action(
        app,
        ui,
        th,
        origin.x,
        origin.y,
        w,
        "Radar",
        "New releases from your artists",
        "radar:refresh",
        i18n::t("Refresh"),
        Some("repeat"),
        15.0,
        15.0,
        128.0,
        38.0,
        disabled,
    );
    if refreshed {
        app.refresh_radar();
    }
    if releases.is_empty() {
        let y = origin.y + header_h + 16.0;
        if !app.radar_error.is_empty() {
            let err = app.radar_error.clone();
            let retry = draw_error_banner(app, ui, th, pos2(origin.x, y), w, &err, "Try again");
            if retry {
                app.refresh_radar();
            }
            return header_h + 16.0 + 66.0;
        }
        let loading = app.radar_loading || !app.radar_loaded;
        let (title, note) = if loading {
            ("Loading new releases...", "New releases from your artists")
        } else {
            (
                "No new releases from your artists this month.",
                "Check back later, or refresh to look again.",
            )
        };
        let h = radar_message_card(ui, th, pos2(origin.x, y), w, title, note);
        return header_h + 16.0 + h;
    }
    let mut y = origin.y + header_h + 16.0;
    if !app.radar_error.is_empty() {
        let err = app.radar_error.clone();
        let retry = draw_error_banner(app, ui, th, pos2(origin.x, y), w, &err, "Try again");
        if retry {
            app.refresh_radar();
        }
        y += 66.0 + 16.0;
    }
    let line_h = body_line_h(14.0);
    draw_top_text(
        ui,
        Rect::from_min_size(pos2(origin.x, y), vec2(w, line_h.max(1.0))),
        &releases_label(releases.len()),
        14.0,
        th.text_dim,
        Align::Min,
        false,
        false,
    );
    y += line_h + 10.0;
    let specs = [
        ActionSpec {
            label: "Play",
            icon: Some("play"),
            icon_size: 15.0,
            w: 104.0,
            accent: true,
            flat: false,
            disabled: false,
            text_size: 15.0,
        },
        ActionSpec {
            label: "Shuffle",
            icon: Some("shuffle"),
            icon_size: 15.0,
            w: 136.0,
            accent: false,
            flat: false,
            disabled: false,
            text_size: 15.0,
        },
    ];
    let (ah, clicked) = styled_action_flow(
        app,
        ui,
        th,
        "radar:list-actions",
        pos2(origin.x, y),
        w,
        38.0,
        &specs,
    );
    if let Some(0) = clicked {
        play_radar_previews(app, false);
    } else if let Some(1) = clicked {
        play_radar_previews(app, true);
    }
    y += ah + 16.0;
    let list_h = radar_release_list_panel(app, ui, th, pos2(origin.x, y), w, releases);
    y += list_h;
    y - origin.y
}

fn radar_track_list_panel(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    release: &RadarRelease,
    tracks: &[RadarTrack],
    songs: &[Song],
) -> f32 {
    let n = tracks.len();
    if n == 0 {
        return 0.0;
    }
    let row_h = 48.0;
    let pad = 6.0;
    let h = pad * 2.0 + n as f32 * row_h;
    let panel = Rect::from_min_size(origin, vec2(w, h));
    theme::glass_panel(ui.painter(), panel, 16.0, th);
    let inner_w = w - 2.0 * pad;
    let ix = panel.left() + pad;
    let painter = ui.painter().clone();
    let held = radar_held(app, release);
    let mut clicked_idx: Option<usize> = None;
    for (idx, track) in tracks.iter().enumerate() {
        let row_top = panel.top() + pad + idx as f32 * row_h;
        let row = Rect::from_min_size(pos2(ix, row_top), vec2(inner_w, row_h));
        let key = format!("radar:track:{}:{}:{}", release.id, idx, track.id);
        let resp = ui.interact(
            row,
            ui.make_persistent_id(("radar_track_row", &key)),
            Sense::click(),
        );
        let hovered = resp.hovered() || pointer_in(ui, row);
        let hover_t = theme::animate_hover(ui.ctx(), resp.id, hovered);
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if hover_t > 0.001 {
            theme::fill_rrect(&painter, row, 8.0, theme::hover_alpha(th, (0x0C as f32 * hover_t).round() as u8));
        }
        let ok = radar_preview_ok(&track.preview);
        let num = if track.track_position > 0 {
            track.track_position
        } else {
            (idx + 1) as i32
        };
        let num_w = 34.0;
        let trail_w = 34.0;
        draw_row_text(
            ui,
            Rect::from_min_max(pos2(ix + 8.0, row_top), pos2(ix + num_w, row_top + row_h)),
            &format!("{}", num),
            13.0,
            th.text_dim,
            Align::Min,
            false,
            false,
        );
        let text_right = ix + inner_w - trail_w - 6.0;
        let title = if track.title.trim().is_empty() {
            i18n::t("Unknown title").to_string()
        } else {
            track.title.trim().to_string()
        };
        let title_color = if !ok && !held { th.faint } else { th.text };
        draw_row_text(
            ui,
            Rect::from_min_max(
                pos2(ix + num_w, row_top + row_h / 2.0 - 19.0),
                pos2(text_right, row_top + row_h / 2.0 - 1.0),
            ),
            &title,
            14.0,
            title_color,
            Align::Min,
            held,
            true,
        );
        let mut subtitle = String::new();
        if track.duration > 0 {
            subtitle = format_duration(track.duration as i64);
        }
        if !radar_is_by(release, &track.artist) && !track.artist.trim().is_empty() {
            if subtitle.is_empty() {
                subtitle = track.artist.trim().to_string();
            } else {
                subtitle = format!("{} · {}", track.artist.trim(), subtitle);
            }
        }
        if !subtitle.is_empty() {
            draw_row_text(
                ui,
                Rect::from_min_max(
                    pos2(ix + num_w, row_top + row_h / 2.0 + 1.0),
                    pos2(text_right, row_top + row_h / 2.0 + 20.0),
                ),
                &subtitle,
                12.0,
                th.text_dim,
                Align::Min,
                false,
                true,
            );
        }
        let trail_x = ix + inner_w - trail_w - 2.0;
        let trail_rect = Rect::from_min_size(pos2(trail_x, row_top), vec2(trail_w, row_h));
        if held {
            draw_radar_trail_check(ui, trail_rect, th.accent);
        } else if ok {
            widgets::paint_icon_centered(
                ui,
                &mut app.images,
                trail_rect,
                "play",
                13.0,
                IconColor::Custom(th.text_dim),
            );
        }
        if idx + 1 < n {
            wrapped_row_separator(&painter, ix, inner_w, row_top + row_h, th);
        }
        if resp.clicked() {
            clicked_idx = Some(idx);
        }
    }
    if let Some(idx) = clicked_idx {
        if idx < tracks.len() {
            if !radar_preview_ok(&tracks[idx].preview) {
                app.set_note_error(i18n::t("No preview for this song."));
            } else if idx < songs.len() {
                app.play_list(songs, idx, false);
            }
        }
    }
    h
}

fn radar_release_body(
    app: &mut App,
    ui: &mut Ui,
    th: &Theme,
    origin: Pos2,
    w: f32,
    release: &RadarRelease,
) -> f32 {
    let x = origin.x;
    let mut y = origin.y;
    let back_w = 96.0f32.min(w).max(1.0);
    let back_rect = Rect::from_min_size(pos2(x, y), vec2(back_w, 34.0));
    let back = styled_button(
        app,
        ui,
        th,
        back_rect,
        "radar:detail:back",
        "Back",
        Some("chevron-left"),
        15.0,
        false,
        true,
        false,
        14.0,
    );
    y += 34.0 + 6.0;
    if back {
        app.ui.radar_release_id.clear();
        app.ui.scroll_to_top = true;
        return 40.0;
    }
    let mut cover_size = 268.0f32;
    if cover_size > w * 62.0 / 100.0 {
        cover_size = w * 62.0 / 100.0;
    }
    if cover_size < 150.0 {
        cover_size = 150.0;
    }
    if cover_size > w {
        cover_size = w.max(1.0);
    }
    let title = if release.title.trim().is_empty() {
        i18n::t("Unknown album").to_string()
    } else {
        release.title.trim().to_string()
    };
    let cover_rect = Rect::from_min_size(pos2(x, y), Vec2::splat(cover_size));
    theme::shadow_rrect(ui.painter(), cover_rect, 12.0, 10.0, 120);
    let cover_url = radar_cover_url(release);
    widgets::paint_cover_url(
        ui,
        &mut app.images,
        cover_rect,
        &cover_url,
        &title,
        &release.id,
        12.0,
        0.0,
    );
    y += cover_size + 14.0;
    let title_h = draw_detail_title(ui, th, pos2(x, y), w, &title);
    y += title_h + 2.0;
    let byline = radar_byline(release);
    let byline_h = 26.0;
    let byline_rect = Rect::from_min_size(pos2(x, y), vec2(w, byline_h));
    if release.artist_id.trim().is_empty() {
        draw_row_text(
            ui,
            byline_rect,
            &byline,
            16.0,
            th.text_dim,
            Align::Min,
            false,
            true,
        );
    } else {
        let resp = ui.interact(
            byline_rect,
            ui.make_persistent_id(("radar_byline", &release.id)),
            Sense::click(),
        );
        let hovered = resp.hovered() || pointer_in(ui, byline_rect);
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let ht = theme::animate_hover(ui.ctx(), resp.id, hovered);
        let col = theme::lerp_color(th.text_dim, th.accent, ht);
        draw_row_text(ui, byline_rect, &byline, 16.0, col, Align::Min, true, true);
        if resp.clicked() {
            app.open_artist(Artist {
                name: byline.clone(),
                ..Default::default()
            });
        }
    }
    y += byline_h + 2.0;
    let tracks = app
        .radar_track_lists
        .get(&release.id)
        .cloned()
        .unwrap_or_default();
    let loading = app.radar_track_loading.contains(&release.id);
    let err_text = app
        .radar_track_errors
        .get(&release.id)
        .cloned()
        .unwrap_or_default();
    let meta = radar_meta_line(release, &tracks);
    let meta_max_w = w.min(900.0).max(40.0);
    let meta_lines = wrapped_text_lines(ui, &meta, 15.0, false, meta_max_w);
    flow_text_wrap(ui, x, y, &meta, 15.0, false, th.text_dim, meta_max_w);
    let meta_h = meta_lines as f32 * body_line_h(15.0);
    y += meta_h + 8.0;

    let mut all_songs: Vec<Song> = Vec::with_capacity(tracks.len());
    let mut preview_songs: Vec<Song> = Vec::new();
    for track in &tracks {
        let song = radar_track_song(release, track);
        if radar_preview_ok(&track.preview) {
            preview_songs.push(song.clone());
        }
        all_songs.push(song);
    }
    let playable = !preview_songs.is_empty();
    let has_link = !release.link.trim().is_empty();
    let mut specs = vec![
        ActionSpec {
            label: "Play",
            icon: Some("play"),
            icon_size: 15.0,
            w: 96.0,
            accent: true,
            flat: false,
            disabled: !playable,
            text_size: 15.0,
        },
        ActionSpec {
            label: "Shuffle",
            icon: Some("shuffle"),
            icon_size: 15.0,
            w: 126.0,
            accent: false,
            flat: false,
            disabled: !playable,
            text_size: 15.0,
        },
    ];
    let deezer_idx = if has_link {
        specs.push(ActionSpec {
            label: "Open in Deezer",
            icon: None,
            icon_size: 0.0,
            w: 172.0,
            accent: false,
            flat: false,
            disabled: false,
            text_size: 13.0,
        });
        Some(specs.len() - 1)
    } else { None };
    specs.push(ActionSpec {
        label: "Hide",
        icon: None,
        icon_size: 0.0,
        w: 88.0,
        accent: false,
        flat: true,
        disabled: false,
        text_size: 13.0,
    });
    let hide_idx = specs.len() - 1;
    specs.push(ActionSpec {
        label: "Stop Following",
        icon: None,
        icon_size: 0.0,
        w: 148.0,
        accent: false,
        flat: true,
        disabled: false,
        text_size: 13.0,
    });
    let unfollow_idx = specs.len() - 1;
    let key_prefix = format!("radar:detail-actions:{}", release.id);
    let (ah, clicked) = styled_action_flow(app, ui, th, &key_prefix, pos2(x, y), w, 38.0, &specs);
    y += ah + 14.0;
    if let Some(idx) = clicked {
        if Some(idx) == deezer_idx {
            if has_link {
                crate::platform::open_external(release.link.trim());
            }
        } else if idx == hide_idx {
            app.radar_hide_release(&release.id);
            app.ui.radar_release_id.clear();
            app.ui.scroll_to_top = true;
            return y - origin.y;
        } else if idx == unfollow_idx {
            let art = ArtistRef { id: release.artist_id.clone(), name: release.artist_name.clone() };
            app.radar_unfollow_artist(&art);
            app.ui.radar_release_id.clear();
            app.ui.scroll_to_top = true;
            return y - origin.y;
        } else if idx == 0 {
            if playable {
                app.play_list(&preview_songs, 0, false);
            }
        } else if idx == 1 {
            if playable {
                app.play_list(&preview_songs, 0, true);
            }
        }
    }
    if !tracks.is_empty() {
        let h = radar_track_list_panel(app, ui, th, pos2(x, y), w, release, &tracks, &all_songs);
        y += h;
    } else if loading {
        let h = radar_message_card_raw(ui, th, pos2(x, y), w, i18n::t("Loading tracks..."), &byline);
        y += h;
    } else if !err_text.is_empty() {
        let retry = draw_error_banner(app, ui, th, pos2(x, y), w, &err_text, "Try again");
        y += 66.0;
        if retry {
            app.radar_track_errors.remove(&release.id);
            app.ensure_radar_tracks(&release.id);
        }
    } else {
        let h = radar_message_card_raw(ui, th, pos2(x, y), w, i18n::t("Loading tracks..."), &byline);
        y += h;
    }
    y - origin.y
}

fn draw_radar(app: &mut App, ui: &mut Ui, rect: Rect, th: &Theme, sc: f32) {
    app.maybe_auto_refresh_radar();
    let enabled = app.cfg.radar_enabled;
    let snap = radar_snapshot(ui.ctx(), app);
    let releases = &snap.releases;
    let mut sel_idx = if app.ui.radar_release_id.is_empty() {
        None
    } else {
        releases.iter().position(|r| r.id == app.ui.radar_release_id)
    };
    if !enabled {
        app.ui.radar_release_id.clear();
        sel_idx = None;
    } else if sel_idx.is_none() && !app.ui.radar_release_id.is_empty() {
        app.ui.radar_release_id.clear();
    }
    let sel_release = sel_idx.map(|i| &releases[i]);
    if let Some(rel) = sel_release {
        if !app.radar_track_lists.contains_key(&rel.id)
            && !app.radar_track_loading.contains(&rel.id)
            && !app.radar_track_errors.contains_key(&rel.id)
        {
            app.ensure_radar_tracks(&rel.id);
        }
    }
    let key = match sel_release {
        Some(rel) => format!("radar:{}", rel.id),
        None => "radar".to_string(),
    };
    page_scroll(ui, app, rect, 92.0 * sc, &key, |app, ui, w| {
        let origin = ui.cursor().min;
        let h = if !enabled {
            radar_off_body(app, ui, th, origin, w)
        } else if let Some(rel) = sel_release {
            radar_release_body(app, ui, th, origin, w, rel)
        } else {
            radar_list_body(app, ui, th, origin, w, releases)
        };
        ui.add_space(h.max(0.0));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn song(id: &str, title: &str, artist: &str, duration: i32, rating: i32) -> Song {
        Song {
            id: id.to_string(),
            title: title.to_string(),
            artist: artist.to_string(),
            duration,
            user_rating: rating,
            ..Default::default()
        }
    }

    fn song_album(id: &str, title: &str, album: &str, artist: &str, duration: i32, rating: i32) -> Song {
        Song {
            album: album.to_string(),
            ..song(id, title, artist, duration, rating)
        }
    }

    #[test]
    fn sort_headers_cycle_three_states() {
        assert_eq!(
            next_song_sort(None, SongSortColumn::Title),
            Some(SongSort { column: SongSortColumn::Title, dir: SongSortDir::Asc })
        );
        let desc = SongSort { column: SongSortColumn::Title, dir: SongSortDir::Desc };
        assert_eq!(next_song_sort(Some(SongSort { column: SongSortColumn::Title, dir: SongSortDir::Asc }), SongSortColumn::Title), Some(desc));
        assert_eq!(next_song_sort(Some(desc), SongSortColumn::Title), None);

        assert_eq!(
            next_song_sort(None, SongSortColumn::Rating),
            Some(SongSort { column: SongSortColumn::Rating, dir: SongSortDir::Desc })
        );
        assert_eq!(
            next_song_sort(None, SongSortColumn::Duration),
            Some(SongSort { column: SongSortColumn::Duration, dir: SongSortDir::Asc })
        );
        assert_eq!(
            next_song_sort(None, SongSortColumn::Artist),
            Some(SongSort { column: SongSortColumn::Artist, dir: SongSortDir::Asc })
        );
        assert_eq!(
            next_song_sort(None, SongSortColumn::Album),
            Some(SongSort { column: SongSortColumn::Album, dir: SongSortDir::Asc })
        );
    }

    #[test]
    fn song_sort_orders_text_rating_and_duration() {
        let mut songs = vec![
            song_album("1", "Beta", "Nocturne", "Zed", 240, 3),
            song_album("2", "alpha", "Aurora", "Amy", 120, 5),
            song_album("3", "Gamma", "Mirage", "Bob", 300, 1),
        ];
        let mut ratings = HashMap::new();
        ratings.insert("3".to_string(), 4);

        sort_songs(&mut songs, SongSort { column: SongSortColumn::Title, dir: SongSortDir::Asc }, &ratings);
        assert_eq!(songs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["2", "1", "3"]);
        sort_songs(&mut songs, SongSort { column: SongSortColumn::Title, dir: SongSortDir::Desc }, &ratings);
        assert_eq!(songs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["3", "1", "2"]);

        sort_songs(&mut songs, SongSort { column: SongSortColumn::Artist, dir: SongSortDir::Asc }, &ratings);
        assert_eq!(songs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["2", "3", "1"]);

        sort_songs(&mut songs, SongSort { column: SongSortColumn::Album, dir: SongSortDir::Asc }, &ratings);
        assert_eq!(songs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["2", "3", "1"]);
        sort_songs(&mut songs, SongSort { column: SongSortColumn::Album, dir: SongSortDir::Desc }, &ratings);
        assert_eq!(songs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["1", "3", "2"]);

        sort_songs(&mut songs, SongSort { column: SongSortColumn::Rating, dir: SongSortDir::Desc }, &ratings);
        assert_eq!(songs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["2", "3", "1"]);
        sort_songs(&mut songs, SongSort { column: SongSortColumn::Rating, dir: SongSortDir::Asc }, &ratings);
        assert_eq!(songs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["1", "3", "2"]);

        sort_songs(&mut songs, SongSort { column: SongSortColumn::Duration, dir: SongSortDir::Asc }, &ratings);
        assert_eq!(songs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["2", "1", "3"]);
        sort_songs(&mut songs, SongSort { column: SongSortColumn::Duration, dir: SongSortDir::Desc }, &ratings);
        assert_eq!(songs.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["3", "1", "2"]);
    }
}
