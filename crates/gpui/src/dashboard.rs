//! The root view: the cluster as the server's stream last described it.

mod editor;
mod header;
mod history;
mod list;
mod menu;
mod panes;
mod replay;
mod tables;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

#[cfg(test)]
use glurmo_model::AttemptKey;
use glurmo_model::chart::{DAY_S, Timeline};
use glurmo_model::highlight::Highlight;
use glurmo_model::layout::{Grouping, Layout, Path};
use glurmo_model::library::{after, pick};
use glurmo_model::palette::{Coloring, Palette};
use glurmo_model::replay::SPEEDS;
use glurmo_model::summary::{Ticker, node_groups};
use glurmo_model::theme::{DEFAULT_THEME, Theme};
#[cfg(test)]
use glurmo_model::tiles::Spot;
use glurmo_model::tiles::{Board, owner_at};
use glurmo_model::tip::Tip;
use glurmo_model::units::typed_span;
use glurmo_model::usage::Usage;
use glurmo_model::{Cluster, Delta, Login, Occupancies, Owner, Snapshot, UnixTime};
use gpui::{
    App, Context, DispatchPhase, Div, ElementId, Entity, FocusHandle, FontWeight, IntoElement,
    KeyDownEvent, MouseMoveEvent, Pixels, Point, ScrollHandle, ScrollStrategy, SharedString, Size,
    Stateful, Task, UniformListScrollHandle, Window, canvas, div, prelude::*, px, rgb,
};

use crate::colors::Colors;
use crate::feed;
use crate::field::{Edit, Field};
use crate::jobs::{Listing, Picks};
use crate::scene::Scene;
use crate::tiles::Ink;
use crate::tip::Pointed;
use editor::Editor;
use history::Drag;
use menu::Menu;
use replay::Replay;

/// The state of the connection to the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// Not connected yet.
    Connecting,
    /// Following the stream.
    Live,
    /// The stream broke at `since`, last for `why`, and reconnecting has not worked yet.
    Lost {
        /// When it broke.
        since: UnixTime,
        /// Why the last try failed.
        why: String,
    },
}

/// An event off the stream that changes the cluster.
#[derive(Debug)]
pub enum News {
    /// The whole cluster.
    Snapshot(Box<Snapshot>),
    /// One tick's changes.
    Delta(Delta),
}

/// The space around and between panels.
const GAP: Pixels = px(8.);

/// How long a read-only view lights each user.
const HIGHLIGHT_EVERY: Duration = Duration::from_secs(8);

/// The size of the page's text.
const TEXT: Pixels = px(13.);

/// The height of a line of text in a panel, and a panel's padding above and below it, as the web
/// view's `--line` and `--pad`.
const LINE: f32 = 20.;
const PAD: f32 = 6.;

/// The whole window.
pub struct Dashboard {
    /// The server's address, such as `http://127.0.0.1:8765`.
    server: String,
    /// The server's layouts, by name.
    layouts: BTreeMap<String, Layout>,
    /// The name of the layout shown.
    layout_name: String,
    /// The server's themes, by name.
    themes: BTreeMap<String, Theme>,
    /// The name of the theme asked for. The default theme stands in for one the server lacks.
    theme_name: String,
    /// The server's palettes, by name.
    palettes: BTreeMap<String, Palette>,
    /// The name of the palette asked for. Empty asks for the theme's own user colors.
    palette_name: String,
    /// The gear's menu, while it is open.
    menu: Option<Menu>,
    /// The panel builder, while it is open.
    editor: Option<Editor>,
    /// Where the panel builder saves, and where the view finds what it saved: glurmo's configuration
    /// directory on this machine.
    config_dir: Option<PathBuf>,
    /// While the view is read-only, as on a wall display, the task that steps the highlight through
    /// users. Hover lights nothing then.
    read_only: Option<Task<()>>,
    /// The panel the pointer last moved over.
    pointed: Option<Path>,
    /// The panel that fills the window in place of the layout, if one does.
    filled: Option<Path>,
    /// The themes, palettes and layouts, on their way.
    library_read: Option<Task<()>>,
    name: String,
    cluster: Cluster,
    occupancy: Occupancies,
    /// The starts and ends in the cluster shown.
    ticker: Ticker,
    link: Link,
    /// The time the header shows.
    now: UnixTime,
    theme: Option<Theme>,
    colors: Option<Colors>,
    coloring: Option<Coloring>,
    /// The tiles as last painted, with the panel size they fit and how they group nodes.
    scene: Option<(Size<Pixels>, Grouping, Rc<Scene>)>,
    /// The board's height while it overflows its panel.
    overflow: Option<Pixels>,
    tiles: ScrollHandle,
    /// What stays lit while the rest fades.
    highlight: Option<Highlight>,
    /// The tooltip of what the pointer is on in the tiles.
    tip: Option<Pointed>,
    picks: Picks,
    /// The page, which takes the replay keys while no field holds focus.
    page: FocusHandle,
    /// The job list's search field.
    search: Entity<Field>,
    /// The history chart's span, as typed.
    span: Entity<Field>,
    listing: Listing,
    list: UniformListScrollHandle,
    /// The job list's columns, which scroll sideways when the panel is too narrow for them.
    table: ScrollHandle,
    /// Usage around the stretch the history chart shows, or why it could not be read.
    usage: Result<Usage, String>,
    /// The next read of usage, waiting for the timeline to rest or on its way.
    usage_read: Option<Task<()>>,
    /// Where the pointer is across the history chart.
    history_pointer: Option<Pixels>,
    /// What the history chart's timeline was moved to show.
    timeline: Timeline,
    /// A press on the history chart, while the button is down.
    drag: Option<Drag>,
    /// The replay shown, or `None` while the view is live.
    replay: Option<Replay>,
}

impl Dashboard {
    /// A view of the server at `server` in the layout named `layout`, with no cluster yet.
    pub fn new(server: String, layout: String, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| Field::new("user, job, name, node…", cx));
        cx.subscribe(&search, |this, field, edit, cx| {
            this.edit_search(&field, *edit, cx);
        })
        .detach();
        let span = cx.new(|cx| {
            let mut field = Field::new("span", cx);
            field.set_text(typed_span(DAY_S), cx);
            field
        });
        cx.subscribe(&span, |this, field, edit, cx| {
            this.edit_span(&field, *edit, cx);
        })
        .detach();
        Self {
            server,
            layouts: BTreeMap::new(),
            layout_name: layout,
            themes: BTreeMap::new(),
            theme_name: DEFAULT_THEME.to_owned(),
            palettes: BTreeMap::new(),
            palette_name: String::new(),
            menu: None,
            editor: None,
            config_dir: None,
            read_only: None,
            pointed: None,
            filled: None,
            library_read: None,
            name: String::new(),
            cluster: Cluster::default(),
            occupancy: Occupancies::new(),
            ticker: Ticker::default(),
            link: Link::Connecting,
            now: UnixTime::now(),
            theme: None,
            colors: None,
            coloring: None,
            scene: None,
            overflow: None,
            tiles: ScrollHandle::new(),
            highlight: None,
            tip: None,
            picks: Picks::default(),
            page: cx.focus_handle(),
            search,
            span,
            listing: Listing::default(),
            list: UniformListScrollHandle::new(),
            table: ScrollHandle::new(),
            usage: Ok(Usage::default()),
            usage_read: None,
            history_pointer: None,
            timeline: Timeline::default(),
            drag: None,
            replay: None,
        }
    }

    /// Takes the server's `themes`, `palettes` and `layouts`.
    pub fn take_library(
        &mut self,
        themes: BTreeMap<String, Theme>,
        palettes: BTreeMap<String, Palette>,
        layouts: BTreeMap<String, Layout>,
        cx: &mut Context<Self>,
    ) {
        let (mut themes, mut palettes, mut layouts) = (themes, palettes, layouts);
        if let Some(dir) = &self.config_dir {
            add_saved(&mut themes, &dir.join("themes"));
            add_saved(&mut palettes, &dir.join("palettes"));
            add_saved(&mut layouts, &dir.join("layouts"));
        }
        self.themes = themes;
        self.palettes = palettes;
        self.repaint();
        self.take_layouts(layouts, cx);
    }

    /// Saves what the panel builder makes in `dir`, and lays what it holds over the server's library.
    pub fn save_in(&mut self, dir: PathBuf) {
        self.config_dir = Some(dir);
    }

    /// Asks for the theme named `name`.
    pub fn pick_theme(&mut self, name: String) {
        self.theme_name = name;
        self.repaint();
    }

    /// Asks for the palette named `name`, or the theme's own user colors when it is empty.
    pub fn pick_palette(&mut self, name: String) {
        self.palette_name = name;
        self.refresh();
    }

    /// Paints with the theme asked for, or the default one when the server lacks it, else any.
    fn repaint(&mut self) {
        let theme = pick(&self.themes, &self.theme_name, DEFAULT_THEME).map(|(_, theme)| theme);
        self.colors = theme.map(Colors::of);
        self.theme = theme.cloned();
        self.refresh();
    }

    /// Reads the themes, palettes and layouts from the server, in place of any read on its way.
    pub fn read_library(&mut self, cx: &mut Context<Self>) {
        let http = cx.http_client();
        let server = self.server.clone();
        self.library_read = Some(cx.spawn(async move |view, cx| {
            feed::load_library(http, server, view, cx).await;
        }));
    }

    /// Takes the server's `layouts`.
    pub fn take_layouts(&mut self, layouts: BTreeMap<String, Layout>, cx: &mut Context<Self>) {
        let span_s = self.history_span_s();
        self.layouts = layouts;
        self.relayout(span_s, cx);
    }

    /// Shows the layout named after the one shown, or the first after the last.
    fn next_layout(&mut self, cx: &mut Context<Self>) {
        let next = after(&self.layouts, &self.layout_name).or_else(|| self.layouts.keys().next());
        if let Some(name) = next.cloned() {
            self.show_layout(name, cx);
        }
    }

    /// Shows the layout named `name`, whole.
    fn show_layout(&mut self, name: String, cx: &mut Context<Self>) {
        let span_s = self.history_span_s();
        self.layout_name = name;
        self.filled = None;
        self.relayout(span_s, cx);
    }

    /// Catches up with a change of layout, and reads usage again when the layout now looks back
    /// further or less far than `span_s`.
    fn relayout(&mut self, span_s: i64, cx: &mut Context<Self>) {
        self.show_span(cx);
        self.refresh();
        if self.history_span_s() != span_s {
            self.read_usage(Duration::ZERO, cx);
        }
        cx.notify();
    }

    /// The layout shown: the panel builder's draft while it is open, else the one named, once the
    /// server's layouts arrived and if one has its name.
    fn layout(&self) -> Option<&Layout> {
        match &self.editor {
            Some(editor) => Some(&editor.draft),
            None => self.layouts.get(&self.layout_name),
        }
    }

    /// How far back the history panels look unless the timeline picks a span: the longest the layout
    /// gives, else a day.
    fn history_span_s(&self) -> i64 {
        self.layout()
            .and_then(|layout| layout.root.longest_history())
            .unwrap_or(DAY_S)
    }

    /// Takes `login` as the user's, which the job list's `mine` chip keeps.
    pub fn name_me(&mut self, login: Login) {
        self.picks.me = Some(login);
        self.relist();
    }

    /// Marks the stream as followed.
    pub fn connected(&mut self) {
        self.link = Link::Live;
    }

    /// Marks the stream as broken, for `why`, since it first broke.
    pub fn lost(&mut self, why: String) {
        let since = match self.link {
            Link::Lost { since, .. } => since,
            _ => self.now,
        };
        self.link = Link::Lost { since, why };
    }

    /// Shows the time as `now`.
    pub fn tick(&mut self, now: UnixTime) {
        self.now = now;
    }

    /// Applies what one read off the stream brought, then works out who holds which cores once. While
    /// a replay has the screen, it goes to the live view set aside.
    pub fn take_news(&mut self, news: Vec<News>) {
        let (live, ticker) = match &mut self.replay {
            Some(replay) => (&mut replay.aside.cluster, &mut replay.aside.ticker),
            None => (&mut self.cluster, &mut self.ticker),
        };
        for item in news {
            match item {
                News::Snapshot(snapshot) => {
                    self.name = snapshot.name;
                    *live = snapshot.cluster;
                }
                News::Delta(delta) => {
                    ticker.record(live, &delta);
                    live.apply(&delta);
                }
            }
        }
        if self.replay.is_none() {
            self.occupancy = self.cluster.occupancy();
            self.refresh();
        }
    }

    /// Takes `usage` over the last day, or why it could not be read.
    pub fn take_usage(&mut self, usage: Result<Usage, String>) {
        self.usage = usage;
        self.recolor();
    }

    /// Works out what the tiles and rows show, once per change rather than once per frame.
    fn refresh(&mut self) {
        self.coloring = self.coloring();
        self.scene = None;
        self.relist();
    }

    /// Catches up with a change in what a palette ranks users by: the usage, or the stretch the
    /// history chart shows. The tiles and rows stay as they are while their colors hold, so a
    /// timeline that moves on every wheel event costs little.
    fn recolor(&mut self) {
        let coloring = self.coloring();
        if coloring != self.coloring {
            self.coloring = coloring;
            self.scene = None;
            self.relist();
        }
    }

    /// The palette's colors for the cluster shown. A palette that ranks users ranks them by what they
    /// held over the stretch the history chart shows.
    fn coloring(&self) -> Option<Coloring> {
        let used = self.usage.as_ref().map_or_else(
            |_| std::collections::HashMap::new(),
            |usage| {
                let shown = self.timeline.stretch(self.history_span_s(), usage);
                usage.totals(shown.from, shown.from + shown.span_s)
            },
        );
        let theme = self.theme.as_ref()?;
        let palette = self
            .palettes
            .get(&self.palette_name)
            .cloned()
            .unwrap_or_else(|| Palette::of_theme(theme));
        Some(palette.coloring_over(&self.cluster, &self.occupancy, &used))
    }

    /// The tiles fit to a panel of `panel` size, laid out again only when the cluster or the size
    /// changed. Asks for another render when the board starts or stops overflowing the panel.
    fn scene(
        &mut self,
        panel: Size<Pixels>,
        group: Grouping,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Rc<Scene> {
        if let Some((size, grouped, scene)) = &self.scene
            && *size == panel
            && *grouped == group
        {
            return Rc::clone(scene);
        }
        let (Some(theme), Some(coloring)) = (&self.theme, &self.coloring) else {
            return Rc::default();
        };
        let groups = node_groups(&self.cluster, group);
        let board = Board::fit(
            &groups,
            f64::from(f32::from(panel.width)),
            f64::from(f32::from(panel.height)),
        );
        let ink = Ink {
            theme,
            cluster: &self.cluster,
            occupancy: &self.occupancy,
            coloring,
            text: window.text_system(),
            highlight: self.highlight.as_ref(),
            opacity: 1.,
            effects: self
                .replay
                .as_ref()
                .map(|replay| (&replay.reel.effects, replay.playhead.at)),
        };
        let scene = Rc::new(ink.scene(&groups, &board));
        let overflow = (scene.height > panel.height).then_some(scene.height);
        if overflow != self.overflow {
            self.overflow = overflow;
            // A notify while the window prepaints is dropped, so ask on the next frame.
            let view = cx.entity();
            window.on_next_frame(move |_, cx| view.update(cx, |_, cx| cx.notify()));
        }
        self.scene = Some((panel, group, Rc::clone(&scene)));
        scene
    }

    /// Makes the view read-only, as on a wall display, or not. Read-only, hover lights nothing and shows
    /// no tooltip, and the highlight steps through the users who hold cores every 8 s.
    pub fn set_read_only(&mut self, on: bool, cx: &mut Context<Self>) {
        self.tip = None;
        self.light(None, cx);
        self.read_only = on.then(|| {
            cx.spawn(async move |view, cx| {
                loop {
                    cx.background_executor().timer(HIGHLIGHT_EVERY).await;
                    let stepped = view.update(cx, |this, cx| {
                        let next = Highlight::next_holder(
                            &this.cluster,
                            &this.occupancy,
                            this.highlight.as_ref(),
                        );
                        this.light(next, cx);
                    });
                    if stepped.is_err() {
                        return;
                    }
                }
            })
        });
        cx.notify();
    }

    /// Lights what the pointer at `pointer` is on in the tiles, `board` being where the board's top
    /// left sits: the job that holds a core or GPU, else the node. Shows its tooltip.
    fn point(&mut self, pointer: Point<Pixels>, board: Point<Pixels>, cx: &mut Context<Self>) {
        if self.read_only.is_some() {
            return;
        }
        let panel = self.tiles.bounds();
        let found = self
            .scene
            .as_ref()
            .filter(|_| panel.contains(&pointer))
            .and_then(|(size, group, _)| {
                let groups = node_groups(&self.cluster, *group);
                let board_size = |length: Pixels| f64::from(f32::from(length));
                let fitted = Board::fit(&groups, board_size(size.width), board_size(size.height));
                let at = pointer - board;
                let (node, spot) = fitted.spot_at(board_size(at.x), board_size(at.y))?;
                let lit = match owner_at(&self.occupancy, node, spot) {
                    Some(Owner::Attempt(key)) => Highlight::Job(key),
                    _ => Highlight::Node(node.name.clone()),
                };
                Some((lit, Tip::of(&self.cluster, &self.occupancy, node, spot)))
            });
        let (lit, tip) = found.unzip();
        let moved = tip.is_some() || self.tip.is_some();
        self.tip = tip.map(|tip| Pointed::at(tip, pointer, panel));
        let from_tiles = matches!(self.highlight, Some(Highlight::Job(_) | Highlight::Node(_)));
        if lit.is_some() || from_tiles {
            self.light(lit, cx);
        }
        if moved {
            cx.notify();
        }
    }

    /// Lights `lit` in the tiles and the job list, and scrolls the list to the first row it lights
    /// when the pointer found it in the tiles.
    fn light(&mut self, lit: Option<Highlight>, cx: &mut Context<Self>) {
        if self.highlight == lit {
            return;
        }
        self.highlight = lit;
        self.scene = None;
        if matches!(self.highlight, Some(Highlight::Job(_) | Highlight::Node(_)))
            && let Some(index) = self.listing.first_lit(self.highlight.as_ref())
        {
            self.list.scroll_to_item(index, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    /// Where the middle of the first core a job holds sits in the window, and that job. Brief tiles
    /// draw no cores, so on them it is the first GPU a job holds.
    #[cfg(test)]
    pub fn a_held_core(&self) -> (Point<Pixels>, AttemptKey) {
        let (panel, group, _) = self.scene.as_ref().expect("the tiles were painted");
        let groups = node_groups(&self.cluster, *group);
        let length = |length: Pixels| f64::from(f32::from(length));
        let board = Board::fit(&groups, length(panel.width), length(panel.height));
        let origin = self.tiles.bounds().origin;
        let cores = board.tiles.iter().flat_map(|tile| {
            let spots = tile.cores.iter().enumerate();
            spots.map(move |(index, rect)| (tile, Spot::Core(index), *rect))
        });
        let gpus = board.tiles.iter().flat_map(|tile| {
            let spots = tile.gpus.iter().enumerate();
            spots.map(move |(index, rect)| (tile, Spot::Gpu(index), *rect))
        });
        let (rect, key) = cores
            .chain(gpus)
            .find_map(
                |(tile, spot, rect)| match owner_at(&self.occupancy, tile.node, spot) {
                    Some(Owner::Attempt(key)) => Some((rect, key)),
                    _ => None,
                },
            )
            .expect("a job holds a core or GPU");
        #[expect(clippy::cast_possible_truncation, reason = "a few thousand pixels")]
        let middle = gpui::point(
            px((rect.x + rect.w / 2.0) as f32),
            px((rect.y + rect.h / 2.0) as f32),
        );
        (origin + middle, key)
    }

    /// The tiles, nodes grouped as `group` says, on a canvas that fills the panel, or grows past it
    /// and scrolls when even the smallest tiles overflow it. Moving the pointer over them lights what
    /// it is on.
    fn tiles(&self, group: Grouping, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let panel = self.tiles.clone();
        let board = canvas(
            {
                let view = view.clone();
                move |bounds, window, cx| {
                    let visible = Size {
                        width: bounds.size.width,
                        height: panel.bounds().size.height,
                    };
                    view.update(cx, |this, cx| this.scene(visible, group, window, cx))
                }
            },
            move |bounds, scene: Rc<Scene>, window, cx| {
                scene.paint(bounds.origin, window, cx);
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble {
                        view.update(cx, |this, cx| {
                            this.point(event.position, bounds.origin, cx);
                        });
                    }
                });
            },
        )
        .w_full()
        .h_full()
        .when_some(self.overflow, Styled::min_h);
        div()
            .id("tiles")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.tiles)
            .child(board)
    }

    /// A hover listener that lights `lit` while the pointer is on its element.
    fn lights_while_hovered(
        lit: Highlight,
        cx: &mut Context<Self>,
    ) -> impl Fn(&bool, &mut Window, &mut App) + 'static {
        cx.listener(move |this, hovered: &bool, _, cx| {
            if this.read_only.is_some() {
                return;
            }
            if *hovered {
                this.light(Some(lit.clone()), cx);
            } else if this.highlight.as_ref() == Some(&lit) {
                // gpui can tell the next row of the pointer before this one of its leaving.
                this.light(None, cx);
            }
        })
    }

    /// Narrows the job list to what `field` holds as it changes. Escape clears it.
    fn edit_search(&mut self, field: &Entity<Field>, edit: Edit, cx: &mut Context<Self>) {
        match edit {
            Edit::Changed => field.read(cx).text().clone_into(&mut self.picks.text),
            Edit::Cancelled => {
                field.update(cx, |field, cx| field.set_text(String::new(), cx));
                self.picks.text.clear();
            }
            Edit::Committed => return,
        }
        self.relist();
        cx.notify();
    }

    /// While no field holds focus, `l` shows the next layout, `t` the next theme and `p` the next
    /// palette, the theme's own colors coming after the last. `f` fills the window with the panel
    /// under the pointer, and `f` or Escape brings the layout back. While a replay runs, Escape goes
    /// back to live, 0 pauses, and 1 to 5 pick a speed.
    fn press(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        if !self.page.is_focused(window) || modifiers.control || modifiers.alt || modifiers.platform
        {
            return;
        }
        let replaying = self.replay.is_some();
        let editing = self.editor.is_some();
        match keystroke.key.as_str() {
            "escape" if self.menu.is_some() => {
                self.menu = None;
                cx.notify();
            }
            "e" | "escape" if editing => self.close_editor(cx),
            "e" if self.read_only.is_none() => self.open_editor(cx),
            "t" | "p" | "l" | "f" if editing => {}
            "f" | "escape" if self.filled.is_some() => {
                self.filled = None;
                cx.notify();
            }
            "f" => {
                self.filled.clone_from(&self.pointed);
                cx.notify();
            }
            "l" => self.next_layout(cx),
            "t" => {
                let next =
                    after(&self.themes, &self.theme_name).or_else(|| self.themes.keys().next());
                if let Some(next) = next.cloned() {
                    self.pick_theme(next);
                    cx.notify();
                }
            }
            "p" => {
                let next = after(&self.palettes, &self.palette_name).cloned();
                self.pick_palette(next.unwrap_or_default());
                cx.notify();
            }
            "escape" if replaying => self.live(cx),
            "0" if replaying => self.play(None, cx),
            key if replaying => {
                let speed = key
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| SPEEDS.get(n.checked_sub(1)?));
                if let Some(speed) = speed {
                    self.play(Some(*speed), cx);
                }
            }
            _ => {}
        }
    }
}

/// A panel's box, its lines of text `LINE` tall.
fn panel(colors: &Colors) -> Div {
    div()
        .flex()
        .flex_col()
        .size_full()
        .px(px(12.))
        .py(px(PAD))
        .rounded(px(8.))
        .bg(colors.surface)
        .line_height(px(LINE))
}

/// A panel's title, with `detail` beside it in the mono face.
fn heading(title: &str, detail: Option<String>, colors: &Colors) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .mb(px(4.))
        .text_size(px(11.))
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_color(colors.subtle)
                .child(title.to_uppercase()),
        )
        .children(detail.map(|detail| {
            div()
                .ml(px(10.))
                .font_family(colors.mono.clone())
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.muted)
                .child(detail)
        }))
}

/// Adds the files in `dir` to `shelf`, in place of entries with the same name. A file that does not
/// parse is logged and skipped.
fn add_saved<T: serde::de::DeserializeOwned>(
    shelf: &mut BTreeMap<String, T>,
    dir: &std::path::Path,
) {
    for (name, path, value) in glurmo_config::read_files(dir) {
        match value {
            Ok(value) => {
                shelf.insert(name, value);
            }
            Err(error) => log::warn!("{} skipped: {error:#}", path.display()),
        }
    }
}

/// `key` as a key cap.
fn kbd(key: &'static str, colors: &Colors) -> Div {
    div()
        .px(px(5.))
        .rounded(px(3.))
        .bg(colors.overlay)
        .text_color(colors.text)
        .font_family(colors.mono.clone())
        .text_size(px(12.))
        .child(key)
}

/// A small control in the theme's mono face, filled in the text color while `on`.
fn control(id: impl Into<ElementId>, on: bool, colors: &Colors) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(16.))
        .px(px(6.))
        .rounded(px(4.))
        .map(|control| {
            if on {
                control.bg(colors.text).text_color(colors.base)
            } else {
                control.bg(colors.overlay).text_color(colors.text)
            }
        })
}

/// A control that reads `label` and takes clicks, found in tests by its label.
fn chip(label: impl Into<SharedString>, on: bool, colors: &Colors) -> Stateful<Div> {
    let label = label.into();
    let name = label.to_string();
    control(label.clone(), on, colors)
        .cursor_pointer()
        .debug_selector(|| name)
        .child(label)
}

impl Render for Dashboard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div().size_full().flex().flex_col().bg(rgb(0x1a_1b_26));
        let Some(colors) = self.colors.clone() else {
            return page;
        };
        if window.focused(cx).is_none() {
            window.focus(&self.page, cx);
        }
        let resizing = self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.resize.is_some());
        page.track_focus(&self.page)
            .on_key_down(cx.listener(Self::press))
            .bg(colors.base)
            .text_color(colors.text)
            .font_family(colors.sans.clone())
            .text_size(TEXT)
            .p(GAP)
            .relative()
            .map(|page| match self.sidebar(&colors, cx) {
                Some(sidebar) => page.child(
                    div()
                        .flex()
                        .size_full()
                        .gap(GAP)
                        .child(
                            div()
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .child(self.layout_view(&colors, window, cx)),
                        )
                        .child(sidebar),
                ),
                None => page
                    .child(self.layout_view(&colors, window, cx))
                    .child(self.settings(&colors, cx)),
            })
            .when(resizing, |page| {
                page.on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                    this.pull_gap(event.position, cx);
                }))
                .on_mouse_up(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.drop_gap(cx)),
                )
            })
            .children(self.tip.as_ref().map(|tip| tip.render(&colors)))
    }
}

#[cfg(test)]
mod tests {
    use gpui::{Modifiers, TestAppContext, VisualTestContext, point, size};

    use super::*;
    use crate::fixtures;
    use crate::jobs::{Kind, Line, ROW};

    /// The busy fixture in a 1600 by 1300 window, tall enough for full tiles.
    fn busy_window(cx: &mut TestAppContext) -> (gpui::Entity<Dashboard>, &mut VisualTestContext) {
        let (view, cx) = cx.add_window_view(|_, cx| fixtures::dashboard(cx));
        cx.simulate_resize(size(px(1600.), px(1300.)));
        cx.run_until_parked();
        (view, cx)
    }

    #[gpui::test]
    fn t_steps_through_the_themes_and_p_through_the_palettes(cx: &mut TestAppContext) {
        cx.update(fixtures::serve_the_past);
        let (view, cx) = busy_window(cx);
        let base = |view: &gpui::Entity<Dashboard>, cx: &mut VisualTestContext| {
            view.read_with(cx, |this, _| this.colors.as_ref().expect("colors").base)
        };
        let themes = fixtures::themes();
        let rgba = |name: &str| crate::colors::rgba(&themes[name].ui.base);
        assert_eq!(base(&view, cx), rgba("miami"));
        cx.simulate_keystrokes("t");
        assert_eq!(base(&view, cx), rgba("rose-pine"));
        cx.simulate_keystrokes("t");
        assert_eq!(base(&view, cx), rgba("miami"), "and around again");
        let own = view.read_with(cx, |this, _| this.coloring.clone());
        let mut picked = Vec::new();
        for _ in 0..6 {
            cx.simulate_keystrokes("p");
            picked.push(view.read_with(cx, |this, _| this.palette_name.clone()));
        }
        assert_eq!(
            picked,
            ["groups", "mono", "okabe-ito", "time-left", "viridis", ""],
            "then the theme's own colors"
        );
        assert_eq!(view.read_with(cx, |this, _| this.coloring.clone()), own);
        cx.simulate_keystrokes("p p");
        let mono = view.read_with(cx, |this, _| this.coloring.clone());
        assert_ne!(mono, own, "mono paints its own colors");
    }

    #[gpui::test]
    fn hovering_a_core_lights_its_job_and_rows_and_tells_of_it(cx: &mut TestAppContext) {
        let (view, cx) = busy_window(cx);
        let (at, key) = view.read_with(cx, |this, _| this.a_held_core());
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert_eq!(this.highlight, Some(Highlight::Job(key)));
            let tip = &this.tip.as_ref().expect("a tooltip").tip;
            assert!(tip.head.contains(" · core "), "{}", tip.head);
            assert_eq!(tip.rows[0].1, key.job.0.to_string());
            assert!(this.listing.first_lit(this.highlight.as_ref()).is_some());
        });
        cx.simulate_mouse_move(point(px(10.), px(10.)), None, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            assert_eq!(
                this.highlight, None,
                "leaving the tiles clears what they lit"
            );
            assert!(this.tip.is_none());
        });
    }

    /// A point on the job list's first row: past the panel's padding, its title and its headings.
    fn first_row(view: &gpui::Entity<Dashboard>, cx: &mut VisualTestContext) -> Point<Pixels> {
        view.read_with(cx, |this, _| {
            this.tiles.bounds().top_right() + point(px(60.), px(6. + 24. + 20. + 10.))
        })
    }

    #[gpui::test]
    fn hovering_a_job_row_lights_its_jobs(cx: &mut TestAppContext) {
        let (view, cx) = busy_window(cx);
        let row = first_row(&view, cx);
        cx.simulate_mouse_move(row, None, Modifiers::none());
        cx.run_until_parked();
        view.read_with(cx, |this, _| {
            let Some(Line::Row(row)) = this.listing.lines.first() else {
                panic!("a row");
            };
            let keys = row.members().keys.clone();
            assert_eq!(this.highlight, Some(Highlight::Jobs(keys)));
            assert!(this.tip.is_none());
        });
    }

    #[gpui::test]
    fn moving_down_the_list_or_up_lights_the_row_under_the_pointer(cx: &mut TestAppContext) {
        let (view, cx) = busy_window(cx);
        let first = first_row(&view, cx);
        let lit_by = |index: usize, view: &gpui::Entity<Dashboard>, cx: &mut VisualTestContext| {
            view.read_with(cx, |this, _| {
                let Some(Line::Row(row)) = this.listing.lines.get(index) else {
                    panic!("a row at {index}");
                };
                Some(Highlight::Jobs(row.members().keys.clone()))
            })
        };
        for (index, row) in [(0, 0.), (1, 1.), (2, 2.), (1, 1.), (0, 0.)] {
            cx.simulate_mouse_move(first + point(px(0.), ROW * row), None, Modifiers::none());
            cx.run_until_parked();
            let lit = lit_by(index, &view, cx);
            view.read_with(cx, |this, _| assert_eq!(this.highlight, lit, "row {index}"));
        }
    }

    #[gpui::test]
    fn a_click_on_a_group_opens_and_closes_it(cx: &mut TestAppContext) {
        let (view, cx) = busy_window(cx);
        let kinds = |view: &gpui::Entity<Dashboard>, cx: &mut VisualTestContext| {
            view.read_with(cx, |this, _| {
                this.listing
                    .lines
                    .iter()
                    .take(2)
                    .map(|line| match line {
                        Line::Row(row) => Some(row.kind),
                        Line::More(_) => None,
                    })
                    .collect::<Vec<_>>()
            })
        };
        let closed = kinds(&view, cx);
        assert_eq!(closed[0], Some(Kind::Group { open: false }));
        let row = first_row(&view, cx);
        cx.simulate_click(row, Modifiers::none());
        assert_eq!(
            kinds(&view, cx),
            [Some(Kind::Group { open: true }), Some(Kind::Child)]
        );
        cx.simulate_click(row, Modifiers::none());
        assert_eq!(kinds(&view, cx), closed);
    }

    #[gpui::test]
    fn typing_in_the_search_narrows_the_list_and_escape_clears_it(cx: &mut TestAppContext) {
        let (view, cx) = busy_window(cx);
        let everyone = view.read_with(cx, |this, _| this.listing.lines.len());
        let field = cx.debug_bounds("search").expect("a search field");
        cx.simulate_click(field.center(), Modifiers::none());
        cx.simulate_input("wren");
        view.read_with(cx, |this, _| {
            assert_eq!(this.picks.text, "wren");
            assert_eq!(this.listing.lines.len(), 2, "wren has two jobs");
        });
        cx.simulate_keystrokes("backspace escape");
        view.read_with(cx, |this, _| {
            assert_eq!(this.picks.text, "");
            assert_eq!(this.listing.lines.len(), everyone);
        });
        cx.simulate_input("x");
        view.read_with(cx, |this, _| {
            assert_eq!(this.picks.text, "", "escape left the field");
        });
    }

    #[gpui::test]
    fn the_mine_chip_shows_only_once_a_login_is_named(cx: &mut TestAppContext) {
        let (view, cx) = busy_window(cx);
        assert!(cx.debug_bounds("mine").is_none());
        view.update(cx, |this, cx| {
            this.name_me(Login("wren".to_owned()));
            cx.notify();
        });
        cx.run_until_parked();
        let chip = cx.debug_bounds("mine").expect("a mine chip");
        cx.simulate_click(chip.center(), Modifiers::none());
        view.read_with(cx, |this, _| {
            assert_eq!(this.listing.lines.len(), 2, "wren has two jobs");
        });
    }

    #[gpui::test]
    fn a_narrow_window_wraps_the_controls_and_scrolls_the_table_sideways(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| fixtures::dashboard(cx));
        let fits = |cx: &mut gpui::VisualTestContext, width: f32, height: f32| {
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            cx.update(Window::simulate_next_frame);
            cx.run_until_parked();
            let gpu = cx.debug_bounds("gpu").expect("a gpu chip");
            let panel = view.read_with(cx, |this, _| this.table.bounds());
            let scrolls = view.read_with(cx, |this, _| this.table.max_offset().x > px(0.));
            (gpu.right() <= panel.right(), scrolls)
        };
        assert_eq!(fits(cx, 958., 583.), (true, true));
        assert_eq!(fits(cx, 1600., 1000.), (true, false));
    }

    #[gpui::test]
    fn a_board_too_tall_for_its_panel_scrolls_and_one_that_fits_does_not(cx: &mut TestAppContext) {
        let (view, cx) = cx.add_window_view(|_, cx| fixtures::dashboard(cx));
        let scrolls = |cx: &mut gpui::VisualTestContext, width: f32, height: f32| {
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            cx.update(Window::simulate_next_frame);
            cx.run_until_parked();
            view.read_with(cx, |this, _| this.tiles.max_offset().y > px(0.))
        };
        assert!(scrolls(cx, 500., 150.));
        assert!(!scrolls(cx, 1600., 1000.));
    }
}
