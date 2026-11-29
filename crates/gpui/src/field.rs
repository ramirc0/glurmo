//! A one-line text field with a caret, selection, the clipboard and input methods, adapted from gpui's
//! `input` example. It draws in the text style around it, and tells its owner of edits through
//! [`Edit`] events.

use std::ops::Range;

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyBinding,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point,
    ShapedLine, SharedString, Style, TextRun, UTF16Selection, UnderlineStyle, Window, actions, div,
    fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

actions!(
    field,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Commit,
        Cancel,
    ]
);

/// The key context the field's bindings apply in.
const CONTEXT: &str = "Field";

/// The keys that select all, paste, copy and cut.
#[cfg(target_os = "macos")]
const SHORTCUTS: [&str; 4] = ["cmd-a", "cmd-v", "cmd-c", "cmd-x"];
#[cfg(not(target_os = "macos"))]
const SHORTCUTS: [&str; 4] = ["ctrl-a", "ctrl-v", "ctrl-c", "ctrl-x"];

/// Binds the field's keys.
pub fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    let [select_all, paste, copy, cut] = SHORTCUTS;
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new(select_all, SelectAll, context),
        KeyBinding::new(paste, Paste, context),
        KeyBinding::new(copy, Copy, context),
        KeyBinding::new(cut, Cut, context),
        KeyBinding::new("home", Home, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new("enter", Commit, context),
        KeyBinding::new("escape", Cancel, context),
    ]);
}

/// What a field tells its owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    /// The text changed.
    Changed,
    /// Enter was pressed, or a click elsewhere left the field.
    Committed,
    /// Escape was pressed. The field let go of focus.
    Cancelled,
}

/// A one-line text field.
pub struct Field {
    focus: FocusHandle,
    text: String,
    /// What shows, faint, while the field is empty.
    placeholder: SharedString,
    /// What is selected, in bytes, empty at the caret.
    selected: Range<usize>,
    /// Whether the caret sits at the selection's start rather than its end.
    reversed: bool,
    /// What an input method is composing, in bytes.
    marked: Option<Range<usize>>,
    /// The text as last painted, and where its line started, which is left of the field once the text
    /// runs past it.
    painted: Option<(ShapedLine, Bounds<Pixels>)>,
    /// Whether a press is dragging out a selection.
    selecting: bool,
}

impl EventEmitter<Edit> for Field {}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Field {
    /// An empty field that shows `placeholder` until typed in.
    pub fn new(placeholder: impl Into<SharedString>, cx: &App) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            placeholder: placeholder.into(),
            selected: 0..0,
            reversed: false,
            marked: None,
            painted: None,
            selecting: false,
        }
    }

    /// The text typed.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces the text with `text`, the caret at its end, without telling the owner.
    pub fn set_text(&mut self, text: String, cx: &mut Context<Self>) {
        self.selected = text.len()..text.len();
        self.text = text;
        self.reversed = false;
        self.marked = None;
        cx.notify();
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() {
            self.previous_boundary(self.caret())
        } else {
            self.selected.start
        };
        self.move_to(to, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() {
            self.next_boundary(self.caret())
        } else {
            self.selected.end
        };
        self.move_to(to, window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous_boundary(self.caret()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next_boundary(self.caret()), window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.text.len(), window, cx);
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.text.len(), window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            self.select_to(self.previous_boundary(self.caret()), window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            self.select_to(self.next_boundary(self.caret()), window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text.replace('\n', " "), window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            let selected = self.text[self.selected.clone()].to_owned();
            cx.write_to_clipboard(ClipboardItem::new_string(selected));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            self.copy(&Copy, window, cx);
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.selecting = true;
        let at = self.index_at(event.position);
        if event.modifiers.shift {
            self.select_to(at, window, cx);
        } else {
            self.move_to(at, window, cx);
        }
    }

    fn release(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn drag(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            self.select_to(self.index_at(event.position), window, cx);
        }
    }

    /// Commits the text when a press lands elsewhere while the field holds focus, which the press then
    /// takes.
    fn press_elsewhere(&mut self, _: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus.is_focused(window) {
            cx.emit(Edit::Committed);
        }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.reversed {
            self.selected.start = offset;
        } else {
            self.selected.end = offset;
        }
        if self.selected.end < self.selected.start {
            self.reversed = !self.reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn caret(&self) -> usize {
        if self.reversed {
            self.selected.start
        } else {
            self.selected.end
        }
    }

    /// The offset nearest to `position` in the text as last painted.
    fn index_at(&self, position: Point<Pixels>) -> usize {
        let Some((line, bounds)) = &self.painted else {
            return 0;
        };
        if self.text.is_empty() || position.y < bounds.top() {
            return 0;
        }
        if position.y > bounds.bottom() {
            return self.text.len();
        }
        line.closest_index_for_x(position.x - bounds.left())
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .rev()
            .find_map(|(index, _)| (index < offset).then_some(index))
            .unwrap_or(0)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .find_map(|(index, _)| (index > offset).then_some(index))
            .unwrap_or(self.text.len())
    }

    fn utf8_offset(&self, offset: usize) -> usize {
        let mut utf8 = 0;
        let mut utf16 = 0;
        for c in self.text.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += c.len_utf16();
            utf8 += c.len_utf8();
        }
        utf8
    }

    fn utf16_offset(&self, offset: usize) -> usize {
        self.text[..offset.min(self.text.len())]
            .encode_utf16()
            .count()
    }

    fn utf16_range(&self, range: &Range<usize>) -> Range<usize> {
        self.utf16_offset(range.start)..self.utf16_offset(range.end)
    }

    fn utf8_range(&self, range: &Range<usize>) -> Range<usize> {
        self.utf8_offset(range.start)..self.utf8_offset(range.end)
    }

    /// The byte range an input method's `range` names, else what it is composing, else the selection.
    fn target(&self, range: Option<&Range<usize>>) -> Range<usize> {
        range
            .map(|range| self.utf8_range(range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selected.clone())
    }

    /// Puts `new` in place of `range`, and tells the owner.
    fn splice(&mut self, range: &Range<usize>, new: &str, window: &Window, cx: &mut Context<Self>) {
        self.text.replace_range(range.clone(), new);
        window.notify_text_input_changed(&self.focus);
        cx.emit(Edit::Changed);
        cx.notify();
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.utf8_range(&range);
        actual.replace(self.utf16_range(&range));
        Some(self.text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.utf16_range(&self.selected),
            reversed: self.reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selected = self.utf8_range(&range);
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.utf16_range(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.target(range.as_ref());
        let caret = range.start + new.len();
        self.marked = None;
        self.selected = caret..caret;
        self.reversed = false;
        self.splice(&range, new, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        new_selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.target(range.as_ref());
        self.marked = (!new.is_empty()).then(|| range.start..range.start + new.len());
        let start = self.utf16_offset(range.start);
        let length = new.encode_utf16().count();
        self.text.replace_range(range.clone(), new);
        self.selected = new_selected.map_or_else(
            || range.start + new.len()..range.start + new.len(),
            |selected| {
                self.utf8_range(
                    &(start + selected.start.min(length)..start + selected.end.min(length)),
                )
            },
        );
        self.reversed = false;
        window.notify_text_input_changed(&self.focus);
        cx.emit(Edit::Changed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let (line, bounds) = self
            .painted
            .as_ref()
            .filter(|(line, _)| line.text == self.text)?;
        let range = self.utf8_range(&range);
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(range.start), bounds.top()),
            point(bounds.left() + line.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (line, bounds) = self
            .painted
            .as_ref()
            .filter(|(line, _)| line.text == self.text)?;
        Some(self.utf16_offset(line.closest_index_for_x(at.x - bounds.left())))
    }
}

impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .size_full()
            .items_center()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(|_, _: &Commit, _, cx| cx.emit(Edit::Committed)))
            .on_action(cx.listener(|_, _: &Cancel, window, cx| {
                window.blur(cx);
                cx.emit(Edit::Cancelled);
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_move(cx.listener(Self::drag))
            .on_mouse_down_out(cx.listener(Self::press_elsewhere))
            .child(Line { field: cx.entity() })
    }
}

/// The field's text, caret and selection, painted where its owner placed it.
struct Line {
    field: Entity<Field>,
}

/// What painting the line needs, worked out before it paints.
struct Shaped {
    line: ShapedLine,
    /// Where the line starts: left of the field once the text runs past it, so the caret stays in view.
    start: Point<Pixels>,
    caret: Option<PaintQuad>,
    selection: Option<PaintQuad>,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Shaped;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = window.line_height().into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let field = self.field.read(cx);
        let style = window.text_style();
        let faint = |alpha: f32| gpui::Hsla {
            a: style.color.a * alpha,
            ..style.color
        };
        let (shown, color) = if field.text.is_empty() {
            (field.placeholder.clone(), faint(0.5))
        } else {
            (SharedString::from(field.text.clone()), style.color)
        };
        let run = TextRun {
            len: shown.len(),
            font: style.font(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let runs = match &field.marked {
            Some(marked) => [
                TextRun {
                    len: marked.start,
                    ..run.clone()
                },
                TextRun {
                    len: marked.end - marked.start,
                    underline: Some(UnderlineStyle {
                        color: Some(color),
                        thickness: px(1.),
                        wavy: false,
                    }),
                    ..run.clone()
                },
                TextRun {
                    len: shown.len() - marked.end,
                    ..run
                },
            ]
            .into_iter()
            .filter(|run| run.len > 0)
            .collect(),
            None => vec![run],
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(shown, font_size, &runs, None);
        let past = line.x_for_index(field.caret()) + px(1.) - bounds.size.width;
        let start = point(bounds.left() - past.max(px(0.)), bounds.top());
        let x = |offset: usize| start.x + line.x_for_index(offset);
        let (selection, caret) = if field.selected.is_empty() {
            let caret = Bounds::new(
                point(x(field.caret()), bounds.top()),
                size(px(1.), bounds.size.height),
            );
            (None, Some(fill(caret, style.color)))
        } else {
            let selected = Bounds::from_corners(
                point(x(field.selected.start), bounds.top()),
                point(x(field.selected.end), bounds.bottom()),
            );
            (Some(fill(selected, faint(0.3))), None)
        };
        Shaped {
            line,
            start,
            caret,
            selection,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        shaped: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.field.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.field.clone()),
            cx,
        );
        if let Some(selection) = shaped.selection.take() {
            window.paint_quad(selection);
        }
        let line = shaped.line.clone();
        let _ = line.paint(
            shaped.start,
            window.line_height(),
            gpui::TextAlign::Left,
            None,
            window,
            cx,
        );
        if focus.is_focused(window)
            && let Some(caret) = shaped.caret.take()
        {
            window.paint_quad(caret);
        }
        self.field.update(cx, |field, _| {
            field.painted = Some((line, Bounds::new(shaped.start, bounds.size)));
        });
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui::{Modifiers, TestAppContext, VisualTestContext};

    use super::*;

    /// A field alone in a window, focused, with the edits it told of.
    fn focused(
        cx: &mut TestAppContext,
    ) -> (
        Entity<Field>,
        &mut VisualTestContext,
        Rc<RefCell<Vec<Edit>>>,
    ) {
        cx.update(bind_keys);
        let (field, cx) = cx.add_window_view(|_, cx| Field::new("empty", cx));
        let edits = Rc::new(RefCell::new(Vec::new()));
        let told = Rc::clone(&edits);
        cx.update(|window, cx| {
            cx.subscribe(&field, move |_, edit: &Edit, _| {
                told.borrow_mut().push(*edit);
            })
            .detach();
            window.focus(&field.focus_handle(cx), cx);
        });
        cx.run_until_parked();
        (field, cx, edits)
    }

    fn text(field: &Entity<Field>, cx: &mut VisualTestContext) -> String {
        field.read_with(cx, |field, _| field.text().to_owned())
    }

    #[gpui::test]
    fn the_caret_moves_and_typing_goes_in_at_it(cx: &mut TestAppContext) {
        let (field, cx, edits) = focused(cx);
        cx.simulate_input("wren");
        cx.simulate_keystrokes("left left");
        cx.simulate_input("X");
        assert_eq!(text(&field, cx), "wrXen");
        cx.simulate_keystrokes("home delete end backspace");
        assert_eq!(text(&field, cx), "rXe");
        assert!(edits.borrow().iter().all(|edit| *edit == Edit::Changed));
    }

    #[gpui::test]
    fn a_selection_is_replaced_copied_and_pasted(cx: &mut TestAppContext) {
        let (field, cx, _) = focused(cx);
        cx.simulate_input("otter");
        cx.simulate_keystrokes("shift-left shift-left");
        cx.simulate_input("ers");
        assert_eq!(text(&field, cx), "otters");
        let [select_all, paste, copy, _] = SHORTCUTS;
        cx.simulate_keystrokes(&format!("{select_all} {copy} end {paste}"));
        assert_eq!(text(&field, cx), "ottersotters");
        cx.simulate_keystrokes(&format!("{select_all} backspace"));
        assert_eq!(text(&field, cx), "");
    }

    #[gpui::test]
    fn a_click_puts_the_caret_where_it_lands(cx: &mut TestAppContext) {
        let (field, cx, _) = focused(cx);
        cx.simulate_input("heron");
        let left = field.read_with(cx, |field, _| field.painted.as_ref().expect("painted").1);
        cx.simulate_click(left.origin + gpui::point(px(1.), px(1.)), Modifiers::none());
        cx.simulate_input("a ");
        assert_eq!(text(&field, cx), "a heron");
    }

    #[gpui::test]
    fn text_longer_than_the_field_slides_left_to_keep_the_caret_in_view(cx: &mut TestAppContext) {
        let (field, cx, _) = focused(cx);
        cx.simulate_resize(gpui::size(px(80.), px(40.)));
        cx.simulate_input("a search far longer than the field");
        let (caret_x, right) = field.read_with(cx, |field, _| {
            let (line, start) = field.painted.as_ref().expect("painted");
            (
                start.left() + line.x_for_index(field.caret()),
                start.right(),
            )
        });
        assert!(caret_x <= px(80.), "the caret at {caret_x:?} shows");
        assert!(right < caret_x, "the line starts left of the field");
        cx.simulate_keystrokes("home");
        let start = field.read_with(cx, |field, _| field.painted.as_ref().expect("painted").1);
        assert_eq!(start.left(), px(0.), "back at its start");
    }

    #[gpui::test]
    fn enter_commits_and_escape_cancels_and_lets_go(cx: &mut TestAppContext) {
        let (field, cx, edits) = focused(cx);
        cx.simulate_keystrokes("enter");
        assert_eq!(*edits.borrow(), [Edit::Committed]);
        cx.simulate_keystrokes("escape");
        assert_eq!(*edits.borrow(), [Edit::Committed, Edit::Cancelled]);
        let focused = cx.update(|window, cx| field.focus_handle(cx).is_focused(window));
        assert!(!focused);
    }
}
