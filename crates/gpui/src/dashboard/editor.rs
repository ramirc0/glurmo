//! The panel builder: a sidebar that composes the layout shown, covers over its panels to pick them by
//! and drag onto each other to swap them, and grips between panes to resize them by. It saves layouts
//! as RON in glurmo's configuration directory on this machine, where they add to the server's and
//! replace them by file name.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use glurmo_model::layout::{
    Direction, Grouping, Layout, Pane, Path, QueueBy, Size, Span, StackBy, dragged,
};
use glurmo_model::library::file_name_problem;
use gpui::{
    AnyElement, Bounds, Context, Div, ElementId, Entity, Focusable, FontWeight, MouseButton,
    MouseDownEvent, Pixels, Point, Render, Rgba, SharedString, Stateful, Window, canvas, div,
    prelude::*, px,
};

use super::{Dashboard, LINE, control, heading};
use crate::colors::Colors;
use crate::field::{Edit, Field};

/// The sidebar's width.
const SIDEBAR: f32 = 320.;

/// The smallest a pane may be dragged to.
const MIN_PANE: Pixels = px(24.);

/// The panel builder's state while it is open.
pub struct Editor {
    /// The layout being built, which the window shows in place of the one picked.
    pub draft: Layout,
    /// The pane the sidebar edits.
    pub picked: Path,
    /// The file name the draft saves as.
    file: Entity<Field>,
    /// The draft's name.
    name: Entity<Field>,
    /// The picked pane's size, as typed.
    count: Entity<Field>,
    /// A picked History panel's span, as typed.
    span: Entity<Field>,
    /// What the last save did, or why it could not.
    note: String,
    /// Where each pane of a split was drawn, to resize by.
    pub drawn: Rc<RefCell<HashMap<Path, Bounds<Pixels>>>>,
    /// A gap being dragged.
    pub resize: Option<Resize>,
}

/// A gap between two panes being dragged.
pub struct Resize {
    /// The split.
    pub split: Path,
    /// Which way the split runs.
    direction: Direction,
    /// The gap after this pane.
    gap: usize,
    /// Where the drag began, along the split.
    from: Pixels,
    /// Each pane's length when it began.
    before: Vec<Pixels>,
    /// How far the gap has moved.
    moved: Pixels,
}

impl Resize {
    /// The length the pane at `index` follows the pointer to, for the two panes beside the gap.
    pub fn length(&self, index: usize) -> Option<Pixels> {
        let before = *self.before.get(index)?;
        if index == self.gap {
            Some(before + self.moved)
        } else if index == self.gap + 1 {
            Some(before - self.moved)
        } else {
            None
        }
    }

    /// Where `position` lies along the split.
    fn along(&self, position: Point<Pixels>) -> Pixels {
        match self.direction {
            Direction::Horizontal => position.x,
            Direction::Vertical => position.y,
        }
    }
}

/// A pane being dragged onto another, by its path and label.
#[derive(Clone)]
struct Carried(Path, SharedString);

/// What a dragged pane looks like under the pointer: its label.
struct Tag {
    label: SharedString,
    fill: Rgba,
    ink: Rgba,
}

impl Render for Tag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(6.))
            .rounded(px(4.))
            .bg(self.fill)
            .text_color(self.ink)
            .child(self.label.clone())
    }
}

impl Dashboard {
    /// Opens the panel builder on the layout shown.
    pub(super) fn open_editor(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.layout().cloned() else {
            return;
        };
        let name = input(draft.name.clone(), "name", cx);
        cx.subscribe(&name, |this, field, edit, cx| {
            if *edit == Edit::Changed
                && let Some(editor) = &mut this.editor
            {
                field.read(cx).text().clone_into(&mut editor.draft.name);
            }
        })
        .detach();
        let count = input(String::new(), "1", cx);
        cx.subscribe(&count, |this, field, edit, cx| {
            if *edit == Edit::Changed
                && let Ok(count) = field.read(cx).text().parse::<u16>()
            {
                this.edit_draft(cx, |editor| {
                    if let Some(size) = editor.draft.root.size_mut(&editor.picked) {
                        *size = Size::of(size.kind(), count.max(1));
                    }
                });
            }
        })
        .detach();
        let span = input(String::new(), "24", cx);
        cx.subscribe(&span, |this, field, edit, cx| {
            if *edit == Edit::Changed
                && let Ok(count) = field.read(cx).text().parse::<u32>()
            {
                this.edit_draft(cx, |editor| {
                    if let Some(Pane::History { span, .. }) =
                        editor.draft.root.at_mut(&editor.picked)
                    {
                        *span = match span {
                            Span::Hours(_) => Span::Hours(count.max(1)),
                            Span::Days(_) => Span::Days(count.max(1)),
                        };
                    }
                });
            }
        })
        .detach();
        let file = input(self.layout_name.clone(), "file name", cx);
        self.filled = None;
        self.menu = None;
        self.editor = Some(Editor {
            draft,
            picked: Path::root(),
            file,
            name,
            count,
            span,
            note: String::new(),
            drawn: Rc::default(),
            resize: None,
        });
        self.pick(Path::root(), cx);
    }

    /// Closes the panel builder. A draft not saved is dropped.
    pub(super) fn close_editor(&mut self, cx: &mut Context<Self>) {
        let span_s = self.history_span_s();
        self.editor = None;
        self.relayout(span_s, cx);
    }

    /// Picks the pane at `path` to edit, and writes its numbers in their fields.
    fn pick(&mut self, path: Path, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let count = editor
            .draft
            .root
            .size(&path)
            .map_or_else(String::new, |size| size.count().to_string());
        let span = match editor.draft.root.at(&path) {
            Some(Pane::History {
                span: Span::Hours(count) | Span::Days(count),
                ..
            }) => count.to_string(),
            _ => String::new(),
        };
        editor.picked = path;
        editor
            .count
            .update(cx, |field, cx| field.set_text(count, cx));
        editor.span.update(cx, |field, cx| field.set_text(span, cx));
        cx.notify();
    }

    /// Changes the draft through `change`, then catches up with it.
    fn edit_draft(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Editor)) {
        let span_s = self.history_span_s();
        if let Some(editor) = &mut self.editor {
            change(editor);
        }
        self.relayout(span_s, cx);
    }

    /// Replaces the picked pane with `pane`.
    fn replace_picked(&mut self, pane: Pane, cx: &mut Context<Self>) {
        self.edit_draft(cx, |editor| {
            if let Some(picked) = editor.draft.root.at_mut(&editor.picked) {
                *picked = pane;
            }
        });
        if let Some(path) = self.editor.as_ref().map(|editor| editor.picked.clone()) {
            self.pick(path, cx);
        }
    }

    /// Changes the tree through `change`, which gives back the pane to pick next, if any.
    fn reshape(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Pane, &Path) -> Option<Path>,
    ) {
        let mut next = None;
        self.edit_draft(cx, |editor| {
            next = change(&mut editor.draft.root, &editor.picked);
        });
        if let Some(next) = next {
            self.pick(next, cx);
        }
    }

    /// Starts the draft over from the layout named `name`, to save under that name.
    fn start_from(&mut self, name: &str, cx: &mut Context<Self>) {
        let Some(layout) = self.layouts.get(name).cloned() else {
            return;
        };
        let file = self.editor.as_ref().map(|editor| editor.file.clone());
        let label = self.editor.as_ref().map(|editor| editor.name.clone());
        self.edit_draft(cx, |editor| editor.draft = layout.clone());
        if let (Some(file), Some(label)) = (file, label) {
            file.update(cx, |field, cx| field.set_text(name.to_owned(), cx));
            label.update(cx, |field, cx| field.set_text(layout.name, cx));
        }
        self.pick(Path::root(), cx);
    }

    /// Saves the draft as RON in the `layouts` directory, and shows it.
    fn save_draft(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = &self.editor else {
            return;
        };
        let file = editor.file.read(cx).text().to_owned();
        let draft = editor.draft.clone();
        let saved = match (file_name_problem(&file), &self.config_dir) {
            (Some(problem), _) => Err(problem),
            (None, None) => {
                Err("There is no configuration directory. Set HOME or XDG_CONFIG_HOME.".to_owned())
            }
            (None, Some(dir)) => glurmo_config::save(&dir.join("layouts"), &file, &draft)
                .map_err(|error| format!("{error:#}")),
        };
        let note = match saved {
            Ok(path) => {
                self.layouts.insert(file.clone(), draft);
                self.layout_name = file;
                format!("Saved as {}.", path.display())
            }
            Err(why) => why,
        };
        if let Some(editor) = &mut self.editor {
            editor.note = note;
        }
        cx.notify();
    }

    /// The saved file the file name names, if there is one.
    fn saved_file(&self, cx: &Context<Self>) -> Option<std::path::PathBuf> {
        let file = self.editor.as_ref()?.file.read(cx).text().to_owned();
        let path = self
            .config_dir
            .as_ref()?
            .join("layouts")
            .join(format!("{file}.ron"));
        (file_name_problem(&file).is_none() && path.is_file()).then_some(path)
    }

    /// Deletes the saved file the file name names, and reads the server's library again.
    fn forget_saved(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.saved_file(cx) else {
            return;
        };
        let note = match std::fs::remove_file(&path) {
            Ok(()) => format!("{} is no longer saved.", path.display()),
            Err(error) => format!("cannot delete {}: {error}", path.display()),
        };
        if let Some(editor) = &mut self.editor {
            editor.note = note;
        }
        self.read_library(cx);
        cx.notify();
    }

    /// Starts dragging the gap after pane `gap` of the split at `split`, from `position`.
    fn start_resize(
        &mut self,
        split: Path,
        direction: Direction,
        gap: usize,
        position: Point<Pixels>,
    ) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let Some(Pane::Split(_, children)) = editor.draft.root.at(&split) else {
            return;
        };
        let drawn = editor.drawn.borrow();
        let before: Option<Vec<Pixels>> = (0..children.len())
            .map(|index| {
                let bounds = drawn.get(&split.child(index))?;
                Some(match direction {
                    Direction::Horizontal => bounds.size.width,
                    Direction::Vertical => bounds.size.height,
                })
            })
            .collect();
        drop(drawn);
        let Some(before) = before else {
            return;
        };
        let mut resize = Resize {
            split,
            direction,
            gap,
            from: px(0.),
            before,
            moved: px(0.),
        };
        resize.from = resize.along(position);
        editor.resize = Some(resize);
    }

    /// Moves the gap being dragged to follow `position`, as long as both panes beside it stay usable.
    pub(super) fn pull_gap(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(resize) = self
            .editor
            .as_mut()
            .and_then(|editor| editor.resize.as_mut())
        else {
            return;
        };
        let moved = resize.along(position) - resize.from;
        let fits = [resize.gap, resize.gap + 1].iter().all(|&index| {
            let before = resize.before[index];
            let after = if index == resize.gap {
                before + moved
            } else {
                before - moved
            };
            after >= MIN_PANE
        });
        if fits {
            resize.moved = moved;
            cx.notify();
        }
    }

    /// Lets go of the gap being dragged, and sizes the split's panes as they were drawn.
    pub(super) fn drop_gap(&mut self, cx: &mut Context<Self>) {
        let Some(resize) = self.editor.as_mut().and_then(|editor| editor.resize.take()) else {
            return;
        };
        let before: Vec<f64> = resize
            .before
            .iter()
            .map(|length| f64::from(f32::from(*length)))
            .collect();
        let after: Vec<f64> = (0..resize.before.len())
            .map(|index| {
                let length = resize.length(index).unwrap_or(resize.before[index]);
                f64::from(f32::from(length))
            })
            .collect();
        self.edit_draft(cx, |editor| {
            if let Some(Pane::Split(_, children)) = editor.draft.root.at_mut(&resize.split) {
                let sizes: Vec<Size> = children.iter().map(|(size, _)| *size).collect();
                for ((size, _), new) in children
                    .iter_mut()
                    .zip(dragged(&sizes, resize.gap, &before, &after))
                {
                    *size = new;
                }
            }
        });
        if let Some(path) = self.editor.as_ref().map(|editor| editor.picked.clone()) {
            self.pick(path, cx);
        }
    }

    /// The cover over the panel at `path` while the builder is open, tagged with its label. A click
    /// picks the panel, and dragging it onto another swaps them.
    pub(super) fn cover(
        &self,
        path: &Path,
        pane: &Pane,
        colors: &Colors,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let editor = self.editor.as_ref()?;
        let label = SharedString::from(pane.label());
        let picked = editor.picked == *path;
        let carried = Carried(path.clone(), label.clone());
        let (fill, ink) = (colors.overlay, colors.text);
        let (on_click, on_drop) = (path.clone(), path.clone());
        let selector = format!("cover {label}");
        Some(
            div()
                .id(ElementId::from(SharedString::from(format!(
                    "cover {path:?}"
                ))))
                .debug_selector(move || selector)
                .absolute()
                .inset_0()
                .rounded(px(8.))
                .border_2()
                .border_color(if picked { colors.text } else { colors.overlay })
                .bg(Rgba {
                    a: 0.35,
                    ..colors.base
                })
                .cursor_pointer()
                .flex()
                .flex_col()
                .items_start()
                .drag_over::<Carried>(move |style, _, _, _| style.bg(fill))
                .child(
                    div()
                        .m(px(6.))
                        .px(px(6.))
                        .rounded(px(4.))
                        .bg(fill)
                        .text_color(ink)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.pick(on_click.clone(), cx)))
                .on_drag(carried, move |carried, _, _, cx| {
                    cx.new(|_| Tag {
                        label: carried.1.clone(),
                        fill,
                        ink,
                    })
                })
                .on_drop(cx.listener(move |this, carried: &Carried, _, cx| {
                    let (from, to) = (carried.0.clone(), on_drop.clone());
                    this.reshape(cx, |root, _| root.swap(&from, &to).then_some(to.clone()));
                })),
        )
    }

    /// The grip in the gap after pane `gap` of the split at `split`, which resizes the two panes
    /// beside it while dragged.
    pub(super) fn grip(
        split: &Path,
        gap: usize,
        direction: Direction,
        colors: &Colors,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let path = split.clone();
        let selector = format!("grip {split:?} {gap}");
        div()
            .id(ElementId::from(SharedString::from(selector.clone())))
            .debug_selector(move || selector)
            .flex_none()
            .rounded(px(2.))
            .hover(|grip| grip.bg(colors.overlay))
            .map(|grip| match direction {
                Direction::Horizontal => grip.w(super::GAP).h_full().cursor_col_resize(),
                Direction::Vertical => grip.h(super::GAP).w_full().cursor_row_resize(),
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.start_resize(path.clone(), direction, gap, event.position);
                    cx.stop_propagation();
                }),
            )
    }

    /// A zero-size canvas that notes where the pane at `path` was drawn, to resize by.
    pub(super) fn note_bounds(&self, path: &Path) -> Option<AnyElement> {
        let drawn = Rc::clone(&self.editor.as_ref()?.drawn);
        let path = path.clone();
        Some(
            canvas(
                move |bounds, _, _| {
                    drawn.borrow_mut().insert(path, bounds);
                },
                |_, (), _, _| {},
            )
            .absolute()
            .size_full()
            .into_any_element(),
        )
    }

    /// The sidebar: where to start, the layout's name, the picked pane's controls, and saving.
    pub(super) fn sidebar(&self, colors: &Colors, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let editor = self.editor.as_ref()?;
        let starts: Vec<_> = self
            .layouts
            .keys()
            .map(|name| {
                let start = name.clone();
                choice(format!("start {name}"), name.clone(), false, colors)
                    .on_click(cx.listener(move |this, _, _, cx| this.start_from(&start, cx)))
            })
            .collect();
        let name = field("layout name", &editor.name, px(200.), colors, cx);
        Some(
            div()
                .id("sidebar")
                .debug_selector(|| "sidebar".to_owned())
                .flex_none()
                .w(px(SIDEBAR))
                .h_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(8.))
                .bg(colors.surface)
                .line_height(px(LINE))
                .text_color(colors.subtle)
                .overflow_y_scroll()
                .child(
                    heading("build a layout", None, colors).child(
                        div().ml_auto().child(
                            choice("close editor", "close", false, colors)
                                .on_click(cx.listener(|this, _, _, cx| this.close_editor(cx))),
                        ),
                    ),
                )
                .child(row("start from").child(choices().children(starts)))
                .child(row("name").child(name))
                .children(self.pane_controls(colors, cx))
                .child(div().text_color(colors.muted).child(
                    "Drag a panel onto another to swap them. Drag the gap between two panes to resize them.",
                ))
                .children(self.keep_controls(colors, cx)),
        )
    }

    /// The picked pane's controls: where it sits, its size, what it shows or which way it runs, and
    /// splitting or removing it.
    fn pane_controls(&self, colors: &Colors, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(editor) = &self.editor else {
            return Vec::new();
        };
        let Some(picked) = editor.draft.root.at(&editor.picked) else {
            return Vec::new();
        };
        let crumbs: Vec<_> = editor
            .picked
            .lineage()
            .into_iter()
            .enumerate()
            .map(|(depth, step)| {
                let label = editor
                    .draft
                    .root
                    .at(&step)
                    .map_or_else(String::new, Pane::label);
                let on = step == editor.picked;
                choice(format!("crumb {depth}"), label, on, colors)
                    .on_click(cx.listener(move |this, _, _, cx| this.pick(step.clone(), cx)))
            })
            .collect();
        let mut rows = vec![row("pane").child(choices().children(crumbs))];
        if let Some(size) = editor.draft.root.size(&editor.picked) {
            let kinds = Size::KINDS.map(|kind| {
                choice(format!("size {kind}"), kind, size.kind() == kind, colors).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.edit_draft(cx, |editor| {
                            if let Some(size) = editor.draft.root.size_mut(&editor.picked) {
                                *size = Size::of(kind, size.count());
                            }
                        });
                    }),
                )
            });
            let count = field("size count", &editor.count, px(48.), colors, cx);
            rows.push(row("size").child(choices().children(kinds).child(count)));
        }
        match picked {
            Pane::Split(running, _) => {
                let running = *running;
                let ways = [
                    (Direction::Horizontal, "side by side"),
                    (Direction::Vertical, "stacked"),
                ]
                .map(|(direction, label)| {
                    choice(format!("run {label}"), label, running == direction, colors).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.edit_draft(cx, |editor| {
                                if let Some(Pane::Split(running, _)) =
                                    editor.draft.root.at_mut(&editor.picked)
                                {
                                    *running = direction;
                                }
                            });
                        }),
                    )
                });
                rows.push(row("panes").child(choices().children(ways)));
            }
            pane => rows.extend(self.panel_controls(pane, colors, cx)),
        }
        let split = |label: &'static str, direction: Direction, cx: &mut Context<Self>| {
            choice(label, label, false, colors).on_click(cx.listener(move |this, _, _, cx| {
                this.reshape(cx, |root, picked| root.split(picked, direction));
            }))
        };
        let remove = (editor.picked != Path::root()).then(|| {
            choice("remove", "remove", false, colors).on_click(cx.listener(|this, _, _, cx| {
                this.reshape(cx, Pane::remove);
            }))
        });
        rows.push(
            choices()
                .child(split("split side by side", Direction::Horizontal, cx))
                .child(split("split stacked", Direction::Vertical, cx))
                .children(remove),
        );
        rows
    }

    /// The file name, saving and forgetting a saved copy, and what the last of those did.
    fn keep_controls(&self, colors: &Colors, cx: &mut Context<Self>) -> Vec<Div> {
        let Some(editor) = &self.editor else {
            return Vec::new();
        };
        let forget = self.saved_file(cx).map(|_| {
            choice("forget saved copy", "forget saved copy", false, colors)
                .on_click(cx.listener(|this, _, _, cx| this.forget_saved(cx)))
        });
        vec![
            row("file").child(field("file name", &editor.file, px(200.), colors, cx)),
            choices()
                .child(
                    choice("save", "save", false, colors)
                        .on_click(cx.listener(|this, _, _, cx| this.save_draft(cx))),
                )
                .children(forget),
            div().text_color(colors.muted).child(editor.note.clone()),
        ]
    }

    /// The picked panel's kind, and its options.
    fn panel_controls(&self, pane: &Pane, colors: &Colors, cx: &mut Context<Self>) -> Vec<Div> {
        let kinds: Vec<_> = Pane::PANELS
            .iter()
            .map(|panel| {
                let kind = panel.kind();
                let on = pane.kind() == kind;
                option(format!("panel {kind}"), kind, on, panel.clone(), colors, cx)
            })
            .collect();
        let mut rows = vec![row("panel").child(choices().children(kinds))];
        match pane {
            Pane::Tiles { group } => {
                let ways = [
                    (Grouping::Hardware, "hardware"),
                    (Grouping::Partition, "partition"),
                ]
                .map(|(way, label)| {
                    let new = Pane::Tiles { group: way };
                    option(
                        format!("group {label}"),
                        label,
                        *group == way,
                        new,
                        colors,
                        cx,
                    )
                });
                rows.push(row("group by").child(choices().children(ways)));
            }
            Pane::Queue { by } => {
                let ways = [(QueueBy::Partition, "partition"), (QueueBy::Login, "user")].map(
                    |(way, label)| {
                        let new = Pane::Queue { by: way };
                        option(format!("per {label}"), label, *by == way, new, colors, cx)
                    },
                );
                rows.push(row("one row per").child(choices().children(ways)));
            }
            Pane::History { span, stack } => {
                rows.extend(self.history_controls(*span, *stack, colors, cx));
            }
            _ => {}
        }
        rows
    }

    /// A History panel's span, typed with its unit, and the order its users stack in.
    fn history_controls(
        &self,
        span: Span,
        stack: StackBy,
        colors: &Colors,
        cx: &mut Context<Self>,
    ) -> Vec<Div> {
        let Some(editor) = &self.editor else {
            return Vec::new();
        };
        let count = match span {
            Span::Hours(count) | Span::Days(count) => count,
        };
        let units =
            [(Span::Hours(count), "hours"), (Span::Days(count), "days")].map(|(unit, label)| {
                let on = std::mem::discriminant(&unit) == std::mem::discriminant(&span);
                let new = Pane::History { span: unit, stack };
                option(format!("span {label}"), label, on, new, colors, cx)
            });
        let orders = [
            (StackBy::FirstSeen, "first seen"),
            (StackBy::Biggest, "biggest holder"),
            (StackBy::Name, "name"),
        ]
        .map(|(order, label)| {
            let new = Pane::History { span, stack: order };
            option(
                format!("stack {label}"),
                label,
                stack == order,
                new,
                colors,
                cx,
            )
        });
        let typed = field("span count", &editor.span, px(48.), colors, cx);
        vec![
            row("span").child(choices().child(typed).children(units)),
            row("stack by").child(choices().children(orders)),
        ]
    }
}

/// A line of the sidebar, under `label`.
fn row(label: &'static str) -> Div {
    div()
        .flex()
        .items_start()
        .gap(px(8.))
        .child(div().w(px(64.)).flex_none().child(label))
}

/// Choices side by side, wrapping onto more lines as they need.
fn choices() -> Div {
    div().flex().flex_wrap().gap(px(4.)).min_w_0()
}

/// A choice that puts `new` in place of the picked panel.
fn option(
    id: String,
    label: &'static str,
    on: bool,
    new: Pane,
    colors: &Colors,
    cx: &mut Context<Dashboard>,
) -> Stateful<Div> {
    choice(id, label, on, colors)
        .on_click(cx.listener(move |this, _, _, cx| this.replace_picked(new.clone(), cx)))
}

/// A field holding `text`, which reads `placeholder` while empty.
fn input(text: String, placeholder: &'static str, cx: &mut Context<Dashboard>) -> Entity<Field> {
    cx.new(|cx| {
        let mut field = Field::new(placeholder, cx);
        field.set_text(text, cx);
        field
    })
}

/// A choice that reads `label`, filled while `on`, found in tests by `id`.
fn choice(
    id: impl Into<String>,
    label: impl Into<SharedString>,
    on: bool,
    colors: &Colors,
) -> Stateful<Div> {
    let id: String = id.into();
    let selector = id.clone();
    control(ElementId::from(SharedString::from(id)), on, colors)
        .cursor_pointer()
        .font_family(colors.mono.clone())
        .debug_selector(move || selector)
        .child(label.into())
}

/// `field` in a box `width` wide, which a click focuses, found in tests by `id`.
fn field(
    id: &'static str,
    field: &Entity<Field>,
    width: Pixels,
    colors: &Colors,
    cx: &mut Context<Dashboard>,
) -> Stateful<Div> {
    let focus = field.focus_handle(cx);
    control(id, false, colors)
        .w(width)
        .px(px(6.))
        .overflow_hidden()
        .font_family(colors.mono.clone())
        .debug_selector(move || id.to_owned())
        .on_click(move |_, window, cx| window.focus(&focus, cx))
        .child(field.clone())
}

#[cfg(test)]
mod tests {
    use glurmo_model::layout::Direction;
    use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, size};
    use tempfile::TempDir;

    use super::*;
    use crate::fixtures;

    /// The busy fixture in its jobs layout, in a 1600 by 1000 window, saving into a directory of its
    /// own, with the builder open.
    fn building(cx: &mut TestAppContext) -> (Entity<Dashboard>, &mut VisualTestContext, TempDir) {
        cx.update(fixtures::serve_the_past);
        let dir = tempfile::tempdir().unwrap();
        let saves = dir.path().to_owned();
        let (view, cx) = cx.add_window_view(move |_, cx| {
            let mut view = fixtures::dashboard(cx);
            view.save_in(saves);
            view
        });
        cx.simulate_resize(size(px(1600.), px(1000.)));
        cx.run_until_parked();
        cx.simulate_keystrokes("e");
        (view, cx, dir)
    }

    fn click(selector: &'static str, cx: &mut VisualTestContext) {
        let bounds = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(bounds.center(), Modifiers::none());
    }

    fn at(steps: &[usize]) -> Path {
        steps
            .iter()
            .fold(Path::root(), |path, &index| path.child(index))
    }

    fn draft(view: &Entity<Dashboard>, cx: &mut VisualTestContext) -> Layout {
        view.read_with(cx, |this, _| {
            this.editor.as_ref().expect("building").draft.clone()
        })
    }

    /// Types `text` over what the field found by `selector` holds.
    fn retype(selector: &'static str, text: &str, cx: &mut VisualTestContext) {
        click(selector, cx);
        cx.simulate_keystrokes("ctrl-a backspace");
        cx.simulate_input(text);
    }

    #[gpui::test]
    fn the_builder_splits_changes_and_removes_panels_and_escape_drops_the_draft(
        cx: &mut TestAppContext,
    ) {
        let (view, cx, _saves) = building(cx);
        assert!(cx.debug_bounds("sidebar").is_some());
        assert!(
            cx.debug_bounds("gear").is_none(),
            "the sidebar takes its corner"
        );
        click("cover Jobs", cx);
        view.read_with(cx, |this, _| {
            assert_eq!(this.editor.as_ref().expect("building").picked, at(&[1, 1]));
        });
        click("split stacked", cx);
        let split = draft(&view, cx);
        assert!(matches!(
            split.root.at(&at(&[1, 1])),
            Some(Pane::Split(Direction::Vertical, children)) if children.len() == 2
        ));
        click("panel Users", cx);
        assert_eq!(
            draft(&view, cx).root.at(&at(&[1, 1, 1])),
            Some(&Pane::Users)
        );
        assert!(
            cx.debug_bounds("Users").is_some(),
            "the window shows the draft"
        );
        click("remove", cx);
        assert_eq!(draft(&view, cx).root.at(&at(&[1, 1])), Some(&Pane::Jobs));
        cx.simulate_keystrokes("escape");
        view.read_with(cx, |this, _| {
            assert!(this.editor.is_none());
            assert_eq!(this.layout(), Some(&fixtures::layouts()["jobs"]));
        });
    }

    #[gpui::test]
    fn sizes_and_options_follow_their_controls(cx: &mut TestAppContext) {
        let (view, cx, _saves) = building(cx);
        click("cover History, 24 h", cx);
        click("size Fill", cx);
        assert_eq!(draft(&view, cx).root.size(&at(&[2])), Some(Size::Fill(12)));
        retype("size count", "3", cx);
        assert_eq!(draft(&view, cx).root.size(&at(&[2])), Some(Size::Fill(3)));
        click("span days", cx);
        retype("span count", "7", cx);
        assert!(matches!(
            draft(&view, cx).root.at(&at(&[2])),
            Some(Pane::History {
                span: Span::Days(7),
                ..
            })
        ));
        view.read_with(cx, |this, _| assert_eq!(this.history_span_s(), 7 * 86_400));
    }

    #[gpui::test]
    fn save_writes_ron_that_the_view_reads_back_over_the_servers(cx: &mut TestAppContext) {
        let (view, cx, saves) = building(cx);
        retype("layout name", "Wall", cx);
        retype("file name", "my wall", cx);
        click("save", cx);
        let note = view.read_with(cx, |this, _| {
            this.editor.as_ref().expect("building").note.clone()
        });
        assert!(note.contains("characters"), "{note}");
        retype("file name", "wall", cx);
        click("save", cx);
        let file = saves.path().join("layouts/wall.ron");
        let written: Layout =
            glurmo_config::from_ron(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(written.name, "Wall");
        view.update(cx, |this, cx| {
            assert_eq!(this.layout_name, "wall");
            this.take_library(
                fixtures::themes(),
                fixtures::palettes(),
                fixtures::layouts(),
                cx,
            );
            assert!(
                this.layouts.contains_key("wall"),
                "a saved file adds to the server's"
            );
        });
        click("forget saved copy", cx);
        assert!(!file.exists());
    }

    #[gpui::test]
    fn dragging_a_grip_resizes_the_panes_beside_it(cx: &mut TestAppContext) {
        let (view, cx, _saves) = building(cx);
        let grip = cx
            .debug_bounds("grip Path([]) 1")
            .expect("a grip over the history");
        cx.simulate_mouse_down(grip.center(), MouseButton::Left, Modifiers::none());
        for step in 1..=5_u8 {
            let to = grip.center() - point(px(0.), px(20. * f32::from(step)));
            cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
        }
        cx.simulate_mouse_up(
            grip.center() - point(px(0.), px(100.)),
            MouseButton::Left,
            Modifiers::none(),
        );
        let Some(Size::Length(lines)) = draft(&view, cx).root.size(&at(&[2])) else {
            panic!("the history keeps a length");
        };
        assert!(lines > 12, "dragged up 100 px, it grew to {lines} lines");
    }

    #[gpui::test]
    fn dragging_a_panel_onto_another_swaps_them(cx: &mut TestAppContext) {
        let (view, cx, _saves) = building(cx);
        let (from, to) = (
            cx.debug_bounds("cover Jobs").expect("jobs").center(),
            cx.debug_bounds("cover Tiles by hardware")
                .expect("tiles")
                .center(),
        );
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        for step in 1..=10_u8 {
            let between = from + (to - from) * (f32::from(step) / 10.);
            cx.simulate_mouse_move(between, MouseButton::Left, Modifiers::none());
        }
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        let root = draft(&view, cx).root;
        assert_eq!(root.at(&at(&[1, 0])), Some(&Pane::Jobs));
        assert!(matches!(root.at(&at(&[1, 1])), Some(Pane::Tiles { .. })));
    }
}
