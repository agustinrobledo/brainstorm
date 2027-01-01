//! Drives the real view through GPUI's test window: simulated mouse and key
//! events in, store contents out.

use super::*;
use crate::camera::MAX_ZOOM;
use crate::zen::{CLOSE, OPEN};
use crate::interaction::MIN_NODE_SIZE;
use brain_core::Shot;
use gpui::{
    ClipboardItem, Entity, FileDropEvent, Image, ImageFormat, Modifiers,
    TestAppContext, VisualTestContext, size,
};
use gpui_component::Root;
use tempfile::TempDir;

struct Bench<'a> {
    canvas: Entity<Canvas>,
    /// A second connection, standing in for the MCP server and for assertions.
    other: Store,
    cx: &'a mut VisualTestContext,
    _dir: TempDir,
}

fn at(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

const NONE: Modifiers = Modifiers { control: false, alt: false, shift: false, platform: false, function: false };
const SHIFT: Modifiers = Modifiers { shift: true, ..NONE };
/// ⌘ on macOS and Ctrl elsewhere: the test platform reports the host's OS.
#[cfg(target_os = "macos")]
const SECONDARY: Modifiers = Modifiers { platform: true, ..NONE };
#[cfg(not(target_os = "macos"))]
const SECONDARY: Modifiers = Modifiers { control: true, ..NONE };

/// Opens the app on a fresh store holding whatever `seed` wrote, with the
/// camera at identity so screen and world coordinates coincide.
fn open(cx: &mut TestAppContext, seed: impl FnOnce(&Store)) -> Bench<'_> {
    cx.update(|cx| {
        gpui_component::init(cx);
        bind_keys(cx);
        crate::block_editor::bind_keys(cx);
    });
    let dir = tempfile::tempdir().unwrap();
    let other = Store::open(dir.path()).unwrap();
    seed(&other);
    let store = Store::open(dir.path()).unwrap();
    let mut canvas = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| Canvas::new(store, window, cx).unwrap());
        canvas = Some(view.clone());
        Root::new(view, window, cx)
    });
    let canvas = canvas.unwrap();
    canvas.update(cx, |c, cx| {
        c.camera = Camera::default();
        cx.notify();
    });
    cx.run_until_parked();
    Bench { canvas, other, cx, _dir: dir }
}

impl Bench<'_> {
    fn press(&mut self, p: Point<Pixels>, modifiers: Modifiers, click_count: usize) {
        self.cx.simulate_event(MouseDownEvent {
            position: p,
            modifiers,
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
    }

    fn release(&mut self, p: Point<Pixels>) {
        self.cx.simulate_mouse_up(p, MouseButton::Left, NONE);
    }

    fn click(&mut self, p: Point<Pixels>, modifiers: Modifiers) {
        self.press(p, modifiers, 1);
        self.release(p);
    }

    fn double_click(&mut self, p: Point<Pixels>) {
        self.click(p, NONE);
        self.press(p, NONE, 2);
        self.release(p);
    }

    fn drag(&mut self, from: Point<Pixels>, to: Point<Pixels>) {
        self.cx.simulate_mouse_move(from, None, NONE);
        self.press(from, NONE, 1);
        self.cx.simulate_mouse_move(to, MouseButton::Left, NONE);
        self.release(to);
    }

    fn wait(&mut self, millis: u64) {
        self.cx.executor().advance_clock(Duration::from_millis(millis));
        self.cx.run_until_parked();
    }

    /// Lets a note's page finish growing or shrinking.
    fn settle(&mut self, phase: Duration) {
        self.wait(phase.as_millis() as u64);
    }

    fn selected(&mut self) -> Vec<NodeId> {
        self.canvas.read_with(self.cx, |c, _| c.selection.iter().cloned().collect())
    }

    fn assert_selected(&mut self, expected: &[&NodeId]) {
        assert_eq!(self.selected().iter().collect::<Vec<_>>(), expected);
    }

    fn titles(&self) -> Vec<String> {
        self.other.graph().unwrap().nodes.into_iter().map(|n| n.title).collect()
    }
}

fn two_notes(store: &Store) -> (NodeId, NodeId) {
    let a = store.create_note("A", "", Some((100., 100.))).unwrap();
    let b = store.create_note("B", "", Some((500., 100.))).unwrap();
    (a.id, b.id)
}

#[test]
fn only_a_bare_http_url_pastes_as_a_link() {
    assert!(is_url("https://example.com/a?b=c"));
    assert!(is_url("http://localhost:3000"));
    assert!(!is_url("see https://example.com"));
    assert!(!is_url("https://example.com and more"));
    assert!(!is_url("example.com"));
}

#[test]
fn a_picture_is_known_by_its_extension_whatever_follows_the_path() {
    assert_eq!(image_extension("https://x.dev/a/cat.PNG?size=2#top").as_deref(), Some("png"));
    assert_eq!(image_extension("/Users/me/Photo 1.jpeg").as_deref(), Some("jpeg"));
    assert_eq!(image_extension("https://x.dev/page"), None);
    assert_eq!(image_extension("/docs/report.pdf"), None);
    assert_eq!(image_extension("/photos/shot.heic"), None, "GPUI cannot draw HEIC");
}

#[gpui::test]
fn double_click_creates_a_note_and_typing_persists_it(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.double_click(at(300., 200.));
    b.cx.simulate_input("Ownership");
    b.cx.simulate_keystrokes("tab");
    b.cx.simulate_input("moves by default");

    assert_eq!(b.titles(), [""], "nothing is written before the debounce elapses");
    b.wait(350);
    let node = b.other.graph().unwrap().nodes.remove(0);
    assert_eq!((node.title.as_str(), node.body.as_str()), ("Ownership", "moves by default"));
    assert_eq!((node.rect.x, node.rect.y), (280., 180.));

    b.cx.simulate_input("!");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(b.other.graph().unwrap().nodes[0].body, "moves by default!");
    b.settle(CLOSE);
    assert!(b.canvas.read_with(b.cx, |c, _| c.editing.is_none()));
    assert_eq!(b.selected().len(), 1, "the note stays selected after leaving edit mode");
}

#[gpui::test]
fn a_note_left_blank_is_discarded(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.double_click(at(300., 200.));
    assert_eq!(b.titles(), [""]);
    b.cx.simulate_keystrokes("escape");
    b.settle(CLOSE);
    assert_eq!(b.titles(), Vec::<String>::new());
}

#[gpui::test]
fn enter_edits_the_selected_node_and_backspace_there_edits_text(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("enter");
    b.cx.simulate_input("xy");
    b.cx.simulate_keystrokes("backspace escape");
    let nodes = b.other.graph().unwrap().nodes;
    assert_eq!(nodes.len(), 2, "backspace while editing must not delete the node");
    assert_eq!(nodes[0].body, "x");
}

#[gpui::test]
fn click_selects_shift_click_toggles_and_delete_removes(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, bb) = ids.unwrap();

    b.click(at(150., 150.), NONE);
    b.assert_selected(&[&a]);
    b.click(at(550., 150.), SHIFT);
    b.assert_selected(&[&a, &bb]);
    b.click(at(150., 150.), SHIFT);
    b.assert_selected(&[&bb]);
    b.click(at(900., 600.), NONE);
    b.assert_selected(&[]);

    b.click(at(550., 150.), NONE);
    b.cx.simulate_keystrokes("backspace");
    assert_eq!(b.titles(), ["A"]);
}

#[gpui::test]
fn a_deleted_note_waits_in_the_trash_and_a_press_brings_it_back_selected(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| {
        let old = s.create_note("Deleted before", "", None).unwrap();
        s.delete_node(&old.id).unwrap();
        ids = Some(two_notes(s));
    });
    let (_, bb) = ids.unwrap();
    let trashed = |b: &mut Bench| b.canvas.read_with(b.cx, |c, _| c.trash.iter().map(|t| t.node.title.clone()).collect::<Vec<_>>());
    assert_eq!(trashed(&mut b), ["Deleted before"], "what was deleted before the app opened is there");

    b.click(at(550., 150.), NONE);
    b.cx.simulate_keystrokes("backspace");
    assert_eq!(trashed(&mut b), ["B", "Deleted before"]);

    b.canvas.update_in(b.cx, |c, window, cx| {
        c.toggle_trash(cx);
        c.untrash(&bb, window, cx);
    });
    assert_eq!(b.titles(), ["A", "B"]);
    b.assert_selected(&[&bb]);
    assert_eq!(trashed(&mut b), ["Deleted before"]);

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(b.titles(), ["A"], "bringing it back is a step of its own");
    assert_eq!(trashed(&mut b), ["B", "Deleted before"]);
}

#[gpui::test]
fn clicking_a_covered_node_brings_it_to_the_front_and_reloads_keep_it_there(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| {
        let a = s.create_note("A", "", Some((100., 100.))).unwrap();
        let top = s.create_note("B", "", Some((160., 130.))).unwrap();
        ids = Some((a.id, top.id));
    });
    let (a, top) = ids.unwrap();
    let order = |b: &mut Bench| -> Vec<NodeId> {
        b.canvas.read_with(b.cx, |c, _| c.graph.nodes.iter().map(|n| n.id.clone()).collect())
    };
    let overlap = at(200., 150.);
    let only_a = at(110., 110.);
    let empty = at(900., 600.);

    assert_eq!(order(&mut b), [a.clone(), top.clone()]);
    b.click(overlap, NONE);
    b.assert_selected(&[&top]);

    b.click(only_a, NONE);
    assert_eq!(order(&mut b), [top.clone(), a.clone()]);
    b.click(empty, NONE);
    b.click(overlap, NONE);
    b.assert_selected(&[&a]);

    let newer = b.other.create_note("C", "", Some((700., 400.))).unwrap().id;
    b.wait(450);
    assert_eq!(order(&mut b), [newer, top.clone(), a.clone()], "a reload keeps raised nodes above new ones");
    b.click(empty, NONE);
    b.click(overlap, NONE);
    b.assert_selected(&[&a]);
}

#[gpui::test]
fn dragging_moves_every_selected_node_and_persists_on_release(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.cx.simulate_keystrokes("secondary-a");
    b.cx.simulate_mouse_move(at(150., 150.), None, NONE);
    b.press(at(150., 150.), NONE, 1);
    b.cx.simulate_mouse_move(at(190., 120.), MouseButton::Left, NONE);
    let stored = |b: &Bench| -> Vec<(f32, f32)> {
        b.other.graph().unwrap().nodes.iter().map(|n| (n.rect.x, n.rect.y)).collect()
    };
    assert_eq!(stored(&b), [(100., 100.), (500., 100.)], "no write until mouse up");
    b.release(at(190., 120.));
    assert_eq!(stored(&b), [(140., 70.), (540., 70.)]);
    assert_eq!(b.selected().len(), 2);
}

#[gpui::test]
fn a_drag_keeps_going_past_the_window_s_edge_and_ends_there(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.cx.simulate_mouse_move(at(150., 150.), None, NONE);
    b.press(at(150., 150.), NONE, 1);
    b.cx.simulate_mouse_move(at(-50., 130.), MouseButton::Left, NONE);
    b.release(at(-50., 130.));
    let rect = b.other.graph().unwrap().nodes[0].rect;
    assert_eq!((rect.x, rect.y), (-100., 80.), "it followed the pointer out of the window and landed on release");
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(c.interaction, Interaction::Idle)));
}

#[gpui::test]
fn a_drag_held_at_the_edge_moves_the_camera_and_carries_the_card(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let width = b.canvas.update_in(b.cx, |_, window, _| f32::from(window.viewport_size().width));
    let edge = at(width - 2., 150.);
    b.cx.simulate_mouse_move(at(150., 150.), None, NONE);
    b.press(at(150., 150.), NONE, 1);
    b.cx.simulate_mouse_move(edge, MouseButton::Left, NONE);
    // The pressed card, wherever raising it put it in the list.
    let held = |c: &Canvas| c.graph.nodes.iter().find(|n| c.selection.contains(&n.id)).unwrap().rect.x;
    let before = b.canvas.read_with(b.cx, |c, _| (c.camera.offset.x, held(c)));
    b.wait(300);
    let after = b.canvas.read_with(b.cx, |c, _| (c.camera.offset.x, held(c)));
    assert!(after.0 < before.0, "the canvas slid left: {before:?} {after:?}");
    assert!(after.1 > before.1, "the card went on under the pointer: {before:?} {after:?}");
    b.release(edge);
    let settled = b.canvas.read_with(b.cx, |c, _| c.camera.offset.x);
    b.wait(300);
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.camera.offset.x), settled, "the release stops the camera");
}

#[gpui::test]
fn a_drag_away_from_the_edges_leaves_the_camera_alone(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.cx.simulate_mouse_move(at(150., 150.), None, NONE);
    b.press(at(150., 150.), NONE, 1);
    b.cx.simulate_mouse_move(at(300., 200.), MouseButton::Left, NONE);
    let before = b.canvas.read_with(b.cx, |c, _| c.camera.offset);
    b.wait(300);
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.camera.offset), before);
    b.release(at(300., 200.));
}

fn two_notes_only(store: &Store) {
    two_notes(store);
}

#[gpui::test]
fn the_corner_handle_resizes_the_width_with_a_minimum(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.click(at(150., 150.), NONE);
    // A one-line note is 68 tall: its text decides, not the drag.
    b.drag(at(375., 165.), at(435., 315.));
    let rect = b.other.graph().unwrap().nodes[0].rect;
    assert_eq!((rect.x, rect.y, rect.w, rect.h), (100., 100., 340., 68.));
    b.drag(at(435., 165.), at(0., 0.));
    let rect = b.other.graph().unwrap().nodes[0].rect;
    assert_eq!((rect.w, rect.h), (MIN_NODE_SIZE.0, 68.));
}

#[gpui::test]
fn dragging_from_the_edge_handle_connects_and_cmd_l_toggles(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, bb) = ids.unwrap();
    let edges = |b: &Bench| -> Vec<(NodeId, NodeId)> {
        b.other.graph().unwrap().edges.into_iter().map(|e| (e.from, e.to)).collect()
    };

    b.drag(at(150., 150.), at(150., 150.));
    b.drag(at(380., 138.), at(600., 130.));
    assert_eq!(edges(&b), [(a.clone(), bb.clone())]);

    b.drag(at(380., 138.), at(900., 700.));
    assert_eq!(edges(&b).len(), 1, "releasing over empty space connects nothing");

    b.cx.simulate_keystrokes("secondary-a secondary-l");
    assert_eq!(edges(&b), []);
    b.cx.simulate_keystrokes("secondary-l");
    assert_eq!(edges(&b), [(a, bb)]);
}

#[gpui::test]
fn marquee_selects_what_it_touches(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, bb) = ids.unwrap();
    // Below the top bar, which takes presses along the top edge.
    b.press(at(50., 70.), NONE, 1);
    b.cx.simulate_mouse_move(at(120., 120.), MouseButton::Left, NONE);
    b.assert_selected(&[&a]);
    b.cx.simulate_mouse_move(at(520., 300.), MouseButton::Left, NONE);
    b.assert_selected(&[&a, &bb]);
    b.cx.simulate_mouse_move(at(60., 80.), MouseButton::Left, NONE);
    b.release(at(60., 80.));
    b.assert_selected(&[]);
}

#[gpui::test]
fn scroll_pans_cmd_scroll_zooms_around_the_cursor_and_space_drag_pans(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    let scroll = |b: &mut Bench, dy: f32, modifiers| {
        b.cx.simulate_event(ScrollEvent {
            position: at(400., 300.),
            delta: gpui::ScrollDelta::Pixels(at(10., dy)),
            modifiers,
            ..Default::default()
        })
    };
    scroll(&mut b, 25., NONE);
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.camera), Camera { offset: at(10., 25.), zoom: 1.0 });

    let anchor = b.canvas.read_with(b.cx, |c, _| c.camera.to_world(at(400., 300.)));
    scroll(&mut b, 100_000., SECONDARY);
    let camera = b.canvas.read_with(b.cx, |c, _| c.camera);
    assert_eq!(camera.zoom, MAX_ZOOM);
    assert_eq!(camera.to_screen(anchor), at(400., 300.));

    // Back to 100% is a glide, not a jump.
    b.cx.simulate_keystrokes("secondary-0");
    assert_ne!(b.canvas.read_with(b.cx, |c, _| c.camera), Camera::default());
    b.wait(3000);
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.camera), Camera::default());

    b.cx.simulate_event(KeyDownEvent {
        keystroke: gpui::Keystroke::parse("space").unwrap(),
        is_held: false,
        prefer_character_input: false,
    });
    b.drag(at(100., 100.), at(130., 90.));
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.camera.offset), at(30., -10.));
    b.assert_selected(&[]);
}

#[gpui::test]
fn cmd_v_pastes_text_as_a_note_centered_on_the_pointer(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.cx.write_to_clipboard(ClipboardItem::new_string("remember this".into()));
    b.cx.simulate_mouse_move(at(400., 300.), None, NONE);
    b.cx.simulate_keystrokes("secondary-v");
    let node = b.other.graph().unwrap().nodes.remove(0);
    assert_eq!((node.title.as_str(), node.body.as_str()), ("", "remember this"));
    assert_eq!((node.rect.x, node.rect.y), (400. - NOTE_SIZE.0 / 2.0, 300. - NOTE_SIZE.1 / 2.0));
    b.assert_selected(&[&node.id]);
}

#[gpui::test]
fn another_process_s_writes_appear_without_clobbering_the_open_editor(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    b.double_click(at(150., 150.));
    b.cx.simulate_input("mine");

    b.other.create_note("From MCP", "", None).unwrap();
    b.other.update_text(&a, Some("Renamed remotely"), Some("theirs")).unwrap();
    b.wait(450);

    let (count, title, body) = b.canvas.read_with(b.cx, |c, cx| {
        let editor = c.editing.as_ref().unwrap();
        (c.graph.nodes.len(), editor.title.read(cx).value(), editor.body.read(cx).markdown())
    });
    assert_eq!(count, 3, "the foreign note is on the canvas");
    assert_eq!(title, "Renamed remotely", "the untouched field follows the store");
    assert_eq!(body, "mine", "the field being typed in is kept");

    b.cx.simulate_keystrokes("escape");
    let node = b.other.node(&a).unwrap().unwrap();
    assert_eq!((node.title.as_str(), node.body.as_str()), ("Renamed remotely", "mine"));
}

#[gpui::test]
fn a_foreign_move_does_not_yank_a_node_out_of_the_users_hand(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    b.cx.simulate_mouse_move(at(150., 150.), None, NONE);
    b.press(at(150., 150.), NONE, 1);
    b.cx.simulate_mouse_move(at(160., 160.), MouseButton::Left, NONE);
    b.other.set_rect(&a, Rect { x: 900., y: 900., w: 280., h: 180. }).unwrap();
    b.wait(450);
    b.cx.simulate_mouse_move(at(170., 170.), MouseButton::Left, NONE);
    b.release(at(170., 170.));
    let rect = b.other.node(&a).unwrap().unwrap().rect;
    assert_eq!((rect.x, rect.y), (120., 120.));
}

#[gpui::test]
fn cmd_k_filters_and_enter_centers_and_selects_the_match(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
        s.create_note("Zebra", "", Some((5000., 4000.))).unwrap();
    });
    b.cx.simulate_keystrokes("secondary-k");
    b.cx.simulate_input("zeb");
    b.cx.simulate_keystrokes("enter");

    let (palette_open, camera, viewport) = b.cx.update(|window, cx| {
        let c = b.canvas.read(cx);
        (c.palette.is_some(), c.camera, window.viewport_size())
    });
    assert!(!palette_open);
    let center = at(f32::from(viewport.width) / 2., f32::from(viewport.height) / 2.);
    assert_eq!(camera.to_screen(World { x: 5140., y: 4034. }), center);
    let zebra = b.other.graph().unwrap().nodes.remove(2).id;
    b.assert_selected(&[&zebra]);

    b.cx.simulate_keystrokes("secondary-k down down up enter");
    let second = b.other.graph().unwrap().nodes.remove(1).id;
    b.assert_selected(&[&second]);

    b.cx.simulate_keystrokes("secondary-k escape");
    assert!(b.canvas.read_with(b.cx, |c, _| c.palette.is_none()));
    b.cx.simulate_keystrokes("backspace");
    assert_eq!(b.titles(), ["A", "Zebra"], "focus returned to the canvas after the palette");
}

#[gpui::test]
fn the_pointer_moves_the_palettes_one_highlighted_row(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    b.cx.simulate_keystrokes("secondary-k");
    let highlighted = |b: &mut Bench| b.canvas.read_with(b.cx, |c, _| c.palette.as_ref().unwrap().highlighted);
    assert_eq!(highlighted(&mut b), 0);

    let second = b.cx.debug_bounds("palette-row 1").expect("the second row is drawn");
    b.cx.simulate_mouse_move(second.center(), None, NONE);
    assert_eq!(highlighted(&mut b), 1, "hovering a row lights it instead of a second one");

    b.cx.simulate_keystrokes("up");
    assert_eq!(highlighted(&mut b), 0, "the arrows carry on from where the pointer left it");
}

#[gpui::test]
fn enter_in_the_title_moves_to_the_body(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.double_click(at(300., 200.));
    b.cx.simulate_input("T");
    b.cx.simulate_keystrokes("enter");
    b.cx.simulate_input("line one");
    b.cx.simulate_keystrokes("enter");
    b.cx.simulate_input("line two");
    b.cx.simulate_keystrokes("escape");
    let node = b.other.graph().unwrap().nodes.remove(0);
    assert_eq!((node.title.as_str(), node.body.as_str()), ("T", "line one\n\nline two"));
}

/// Opens a new note with the keyboard in its empty body.
fn new_note_body(cx: &mut TestAppContext) -> Bench<'_> {
    let mut b = open(cx, |_| {});
    b.double_click(at(300., 200.));
    b.cx.simulate_keystrokes("enter");
    b.settle(OPEN);
    b
}

fn stored_body(b: &Bench) -> String {
    b.other.graph().unwrap().nodes[0].body.clone()
}

#[gpui::test]
fn a_typed_task_prefix_is_stored_as_a_task(cx: &mut TestAppContext) {
    let b = new_note_body(cx);
    b.cx.simulate_input("- [ ] buy milk");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(stored_body(&b), "- [ ] buy milk");
}

#[gpui::test]
fn a_typed_heading_then_enter_starts_a_paragraph(cx: &mut TestAppContext) {
    let b = new_note_body(cx);
    b.cx.simulate_input("# Title");
    b.cx.simulate_keystrokes("enter");
    b.cx.simulate_input("text");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(stored_body(&b), "# Title\n\ntext");
}

#[gpui::test]
fn a_list_typed_key_by_key_continues_nests_and_ends_on_an_empty_item(cx: &mut TestAppContext) {
    let b = new_note_body(cx);
    b.cx.simulate_keystrokes("1 . space a enter b enter c tab enter enter enter d escape");
    assert_eq!(stored_body(&b), "1. a\n2. b\n   1. c\n\nd");
}

#[gpui::test]
fn shift_enter_breaks_the_line_inside_a_paragraph(cx: &mut TestAppContext) {
    let b = new_note_body(cx);
    b.cx.simulate_input("line one");
    b.cx.simulate_keystrokes("shift-enter");
    b.cx.simulate_input("line two");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(stored_body(&b), "line one\nline two");
}

#[gpui::test]
fn backspace_at_the_start_of_a_block_joins_it_to_the_one_above(cx: &mut TestAppContext) {
    let b = new_note_body(cx);
    b.cx.simulate_input("ab");
    b.cx.simulate_keystrokes("enter");
    b.cx.simulate_input("cd");
    b.cx.simulate_keystrokes("left left backspace");
    b.cx.simulate_input("-");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(stored_body(&b), "ab-cd");
}

#[gpui::test]
fn arrows_cross_between_blocks(cx: &mut TestAppContext) {
    let b = new_note_body(cx);
    b.cx.simulate_input("one");
    b.cx.simulate_keystrokes("enter");
    b.cx.simulate_input("two");
    b.cx.simulate_keystrokes("up");
    b.cx.simulate_input("A");
    b.cx.simulate_keystrokes("right");
    b.cx.simulate_input("B");
    b.cx.simulate_keystrokes("left left");
    b.cx.simulate_input("C");
    b.cx.simulate_keystrokes("down");
    b.cx.simulate_input("D");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(stored_body(&b), "oneAC\n\nBtwoD");
}

#[gpui::test]
fn the_slash_menu_filters_as_you_type_and_enter_picks(cx: &mut TestAppContext) {
    let b = new_note_body(cx);
    b.cx.simulate_input("/head");
    b.cx.simulate_keystrokes("down enter");
    b.cx.simulate_input("Sub");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(stored_body(&b), "## Sub");
}

#[gpui::test]
fn clicking_a_slash_menu_row_picks_it_and_typing_continues_in_the_block(cx: &mut TestAppContext) {
    let mut b = new_note_body(cx);
    b.cx.simulate_input("/");
    // The page's rows start at (601, 140): the title is 35 tall, then 5 apart
    // the first block's row, 43 with the 21 that keeps it off the title. The
    // menu hangs 5 below that, inside 5 of padding: the "Basic" heading (27)
    // over the first row (42), 5 apart from the second, "Heading 1".
    b.click(at(646., 328.), NONE);
    b.cx.simulate_input("Big");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(stored_body(&b), "# Big");
}

#[gpui::test]
fn clicking_a_task_s_box_in_the_editor_checks_it(cx: &mut TestAppContext) {
    let mut b = new_note_body(cx);
    b.cx.simulate_input("[] milk");
    // The box sits past the 21-wide grip gutter, under the title row.
    b.click(at(625., 204.), NONE);
    b.cx.simulate_keystrokes("escape");
    assert_eq!(stored_body(&b), "- [x] milk");
}

#[gpui::test]
fn the_slash_menu_opens_beside_the_block_without_covering_it(cx: &mut TestAppContext) {
    // Enough paragraphs to fill the page, so the last one sits at its bottom.
    let mut b = edit_note(cx, &vec!["p"; 40].join("\n\n"));
    b.cx.simulate_keystrokes(&format!("{}end enter", "down ".repeat(40)));
    b.cx.simulate_input("/");
    b.wait(50);
    let (row, menu) = b.canvas.read_with(b.cx, |c, cx| {
        let body = c.editing.as_ref().unwrap().body.read(cx);
        (body.row_bounds(40), body.menu_bounds())
    });
    assert!(row.top() > px(540.), "the row {row:?} is in the lower half of the window");
    assert!(menu.size.height > px(0.), "the menu is drawn");
    assert!(!row.intersects(&menu), "the menu {menu:?} covers the row {row:?}");
    assert!(menu.bottom() <= px(1080.), "the menu {menu:?} is inside the window");
}

#[gpui::test]
fn escape_closes_the_slash_menu_before_it_ends_the_edit(cx: &mut TestAppContext) {
    let mut b = new_note_body(cx);
    b.cx.simulate_input("/");
    b.cx.simulate_keystrokes("escape");
    assert!(b.canvas.read_with(b.cx, |c, _| c.editing.is_some()), "only the menu closed");
    b.cx.simulate_input("x");
    b.cx.simulate_keystrokes("enter");
    b.cx.simulate_input("y");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(stored_body(&b), "/x\n\ny", "a dismissed menu leaves Enter to the block");
    b.settle(CLOSE);
    assert!(b.canvas.read_with(b.cx, |c, _| c.editing.is_none()));
}

/// Opens a stored note titled "Hello" for editing, the keyboard in its body.
fn edit_note<'a>(cx: &'a mut TestAppContext, body: &str) -> Bench<'a> {
    let mut b = open(cx, |s| {
        s.create_note("Hello", body, Some((100., 100.))).unwrap();
    });
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("enter");
    b.settle(OPEN);
    b
}

fn stored_text(b: &Bench) -> (String, String) {
    let node = b.other.graph().unwrap().nodes.remove(0);
    (node.title, node.body)
}

/// Where a press grabs the grip of the `ix`-th block, and the bottom of that
/// block's row. The grip sits beside the row's line, under any room above it.
fn grip_and_bottom(b: &mut Bench, ix: usize) -> (Point<Pixels>, Point<Pixels>) {
    let row = b.canvas.read_with(b.cx, |c, cx| c.editing.as_ref().unwrap().body.read(cx).row_bounds(ix));
    let grip = at(f32::from(row.left()) + 8., f32::from(row.bottom()) - 11.);
    (grip, at(f32::from(row.center().x), f32::from(row.bottom()) - 2.))
}

#[gpui::test]
fn dragging_a_block_by_its_grip_drops_it_under_another(cx: &mut TestAppContext) {
    let mut b = edit_note(cx, "one\n\ntwo\n\nthree");
    let rect = b.other.graph().unwrap().nodes[0].rect;
    let (grip, _) = grip_and_bottom(&mut b, 0);
    let (_, under_two) = grip_and_bottom(&mut b, 1);
    let (_, under_three) = grip_and_bottom(&mut b, 2);
    b.cx.simulate_mouse_move(grip, None, NONE);
    b.press(grip, NONE, 1);
    b.cx.simulate_mouse_move(under_two, MouseButton::Left, NONE);
    b.cx.simulate_mouse_move(under_three, MouseButton::Left, NONE);
    b.release(under_three);
    b.cx.simulate_input("!");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(
        stored_text(&b),
        ("Hello".into(), "two\n\nthree\n\n!one".into()),
        "the block moved with the caret that was in it"
    );
    assert_eq!(b.other.graph().unwrap().nodes[0].rect, rect, "the card stayed where it was");
}

#[gpui::test]
fn a_dragged_item_takes_its_nested_items_and_the_title_stays_on_top(cx: &mut TestAppContext) {
    let mut b = edit_note(cx, "- a\n  - a1\n- b\n\ntext");
    let (grip, _) = grip_and_bottom(&mut b, 0);
    let (_, under_text) = grip_and_bottom(&mut b, 3);
    b.drag(grip, under_text);
    b.wait(350);
    assert_eq!(stored_text(&b), ("Hello".into(), "- b\n\ntext\n\n- a\n  - a1".into()));

    // Now "text" is the second row. Over the title is not a place to drop it.
    let (grip, _) = grip_and_bottom(&mut b, 1);
    let first = b.canvas.read_with(b.cx, |c, cx| c.editing.as_ref().unwrap().body.read(cx).row_bounds(0));
    b.drag(grip, at(f32::from(first.center().x), f32::from(first.top()) - 20.));
    b.wait(350);
    assert_eq!(stored_text(&b), ("Hello".into(), "text\n\n- b\n- a\n  - a1".into()), "it lands under the title");
}

#[gpui::test]
fn a_grip_dragged_out_of_the_page_moves_neither_the_block_nor_the_card(cx: &mut TestAppContext) {
    let mut b = edit_note(cx, "one\n\ntwo");
    let rect = b.other.graph().unwrap().nodes[0].rect;
    let (grip, _) = grip_and_bottom(&mut b, 0);
    // The page starts at x 591: this is the backdrop, over the note's own card.
    b.drag(grip, at(300., 150.));
    assert!(b.canvas.read_with(b.cx, |c, _| c.editing.is_some()), "the note is still being edited");
    b.cx.simulate_input("!");
    b.cx.simulate_keystrokes("escape");
    let node = b.other.graph().unwrap().nodes.remove(0);
    assert_eq!(node.body, "!one\n\ntwo", "the keyboard stayed in the block that had it");
    assert_eq!(node.rect, rect);
}

#[gpui::test]
fn cmd_shift_arrows_move_the_block_being_typed_in(cx: &mut TestAppContext) {
    let mut b = edit_note(cx, "one\n\ntwo\n\nthree");
    b.cx.simulate_keystrokes("down down secondary-shift-up secondary-shift-up");
    b.wait(350);
    assert_eq!(stored_text(&b), ("Hello".into(), "three\n\none\n\ntwo".into()));

    b.cx.simulate_keystrokes("secondary-shift-up");
    b.cx.simulate_input("!");
    b.cx.simulate_keystrokes("secondary-shift-down escape");
    assert_eq!(
        stored_text(&b),
        ("Hello".into(), "one\n\n!three\n\ntwo".into()),
        "the top block stops under the title, and the keyboard travels with the block"
    );
}

#[gpui::test]
fn enter_inside_the_title_moves_the_rest_of_it_into_a_new_first_block(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        s.create_note("HelloWorld", "rest", Some((100., 100.))).unwrap();
    });
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("enter up left left left left left enter");
    b.cx.simulate_input("!");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(stored_text(&b), ("Hello".into(), "!World\n\nrest".into()));
}

#[gpui::test]
fn backspace_at_the_start_of_the_first_paragraph_joins_it_to_the_title(cx: &mut TestAppContext) {
    let mut b = edit_note(cx, "World\n\n# rest");
    b.cx.simulate_keystrokes("up right backspace");
    b.cx.simulate_input("-");
    b.wait(350);
    assert_eq!(stored_text(&b), ("Hello-World".into(), "# rest".into()));

    // The heading is first now: Backspace makes it a paragraph before it joins the title.
    b.cx.simulate_keystrokes("down home backspace");
    b.wait(350);
    assert_eq!(stored_text(&b), ("Hello-World".into(), "rest".into()));
    b.cx.simulate_keystrokes("backspace escape");
    assert_eq!(stored_text(&b), ("Hello-Worldrest".into(), String::new()));
}

#[gpui::test]
fn opening_a_note_does_not_rewrite_it_and_markdown_outside_the_blocks_survives_an_edit(
    cx: &mut TestAppContext,
) {
    let body = "* loose\n\n> quoted\n\n| a | b |\n| - | - |\n";
    let mut b = open(cx, |s| {
        s.create_note("T", body, Some((100.0, 100.0))).unwrap();
    });
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("enter");
    b.wait(450);
    assert_eq!(stored_body(&b), body, "untouched, the stored text is left as written");

    b.cx.simulate_input("very ");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(stored_body(&b), "- very loose\n\n> quoted\n\n| a | b |\n| - | - |");
}

#[gpui::test]
fn escape_closes_the_shortcuts_before_clearing_the_selection(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    b.click(at(150., 150.), NONE);
    b.canvas.update(b.cx, |c, cx| c.toggle_shortcuts(cx));

    b.cx.simulate_keystrokes("escape");
    assert!(b.canvas.read_with(b.cx, |c, _| c.popover != Some(Popover::Shortcuts)));
    b.assert_selected(&[&a]);

    b.canvas.update(b.cx, |c, cx| c.toggle_shortcuts(cx));
    b.click(at(900., 600.), NONE);
    assert!(b.canvas.read_with(b.cx, |c, _| c.popover != Some(Popover::Shortcuts)));
}

#[gpui::test]
fn cmd_slash_and_cmd_comma_toggle_shortcuts_and_settings(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let open_now = |b: &mut Bench| b.canvas.read_with(b.cx, |c, _| c.popover);
    b.cx.simulate_keystrokes("secondary-/");
    assert_eq!(open_now(&mut b), Some(Popover::Shortcuts));
    b.cx.simulate_keystrokes("secondary-/");
    assert_eq!(open_now(&mut b), None);
    let settings_open = |b: &mut Bench| b.canvas.read_with(b.cx, |c, _| c.settings.is_some());
    b.cx.simulate_keystrokes("secondary-,");
    assert!(settings_open(&mut b));
    b.cx.simulate_keystrokes("secondary-,");
    assert!(!settings_open(&mut b));
}

#[gpui::test]
fn opening_settings_closes_the_popovers(cx: &mut TestAppContext) {
    let b = open(cx, two_notes_only);
    for first in [Canvas::toggle_shortcuts, Canvas::toggle_trash] {
        b.canvas.update(b.cx, |c, cx| first(c, cx));
        b.canvas.update(b.cx, |c, cx| c.toggle_settings(cx));
        assert_eq!(b.canvas.read_with(b.cx, |c, _| (c.popover, c.settings.is_some())), (None, true));
        b.canvas.update(b.cx, |c, cx| c.toggle_settings(cx));
    }
}

#[gpui::test]
fn settings_keep_keys_off_the_canvas_and_escape_closes_them(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("secondary-, backspace");
    assert_eq!(b.titles(), ["A", "B"], "nothing is deleted behind the dialog");

    b.cx.simulate_keystrokes("escape");
    assert!(b.canvas.read_with(b.cx, |c, _| c.settings.is_none()));
    b.assert_selected(&[&a]);
}

#[gpui::test]
fn settings_switch_sections(cx: &mut TestAppContext) {
    use crate::settings::Section;
    let b = open(cx, two_notes_only);
    b.canvas.update(b.cx, |c, cx| c.toggle_settings(cx));
    let section = |b: &Bench| b.canvas.read_with(b.cx, |c, _| c.settings.as_ref().map(|s| s.section));
    assert_eq!(section(&b), Some(Section::Appearance));
    for to in [Section::Claude, Section::Updates] {
        b.canvas.update(b.cx, |c, cx| c.show_section(to, cx));
        b.cx.run_until_parked();
        assert_eq!(section(&b), Some(to));
    }
}

#[gpui::test]
fn switching_the_theme_mode_reapplies_the_theme_colors(cx: &mut TestAppContext) {
    use gpui_component::{ActiveTheme as _, ThemeMode};
    let b = open(cx, two_notes_only);
    b.canvas.update(b.cx, |c, cx| c.toggle_settings(cx));
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        b.cx.update(|_, cx| crate::style::set_mode(mode, cx));
        b.cx.run_until_parked();
        b.cx.update(|_, cx| {
            assert_eq!(cx.theme().mode, mode);
            assert_eq!(cx.theme().background, crate::style::colors(cx).neutral_1);
        });
    }
}

#[gpui::test]
fn picking_a_theme_dresses_the_app_in_its_colors_and_mode(cx: &mut TestAppContext) {
    use crate::backdrop::{Backdrop, Theme, apply};
    use crate::style::colors;
    use gpui_component::{ActiveTheme as _, ThemeMode};
    let b = open(cx, |_| {});
    // (theme, window mode, page as rgb (Sepia's is not one), are the cards dark)
    let expected = [
        (Theme::Sepia, ThemeMode::Dark, 0, true),
        (Theme::Mat, ThemeMode::Dark, 0x24664c, false),
        (Theme::Blueprint, ThemeMode::Dark, 0x1d3fcf, false),
        (Theme::Default, ThemeMode::Light, 0xe9ecf0, false),
    ];
    for (theme, mode, page, dark_cards) in expected {
        b.cx.update(|window, cx| apply(Backdrop { theme, ..Backdrop::DEFAULT }, window, cx));
        b.cx.run_until_parked();
        b.cx.update(|_, cx| {
            let c = colors(cx);
            assert_eq!(cx.theme().mode, mode, "{theme:?}");
            assert_eq!(c.dark, dark_cards, "{theme:?}");
            if theme != Theme::Sepia {
                assert_eq!(c.canvas, gpui::rgb(page).into(), "{theme:?}");
            }
            assert_eq!(cx.theme().background, c.neutral_1, "{theme:?}");
        });
    }
}

#[gpui::test]
fn settings_offer_four_themes_and_no_light_dark_choice(cx: &mut TestAppContext) {
    let b = open(cx, |_| {});
    b.canvas.update(b.cx, |c, cx| c.toggle_settings(cx));
    b.cx.run_until_parked();
    let tiles = ["swatch Default", "swatch Sepia", "swatch Mat", "swatch Blueprint"];
    let xs: Vec<f32> =
        tiles.map(|t| f32::from(b.cx.debug_bounds(t).unwrap_or_else(|| panic!("{t} is drawn")).origin.x)).into();
    assert!(xs.windows(2).all(|w| w[0] < w[1]), "tiles run in that order: {xs:?}");
    for gone in ["theme-system", "theme-light", "theme-dark"] {
        assert!(b.cx.debug_bounds(gone).is_none(), "{gone}");
    }
}

#[gpui::test]
fn a_note_with_a_long_body_is_taller_than_one_with_a_short_body(cx: &mut TestAppContext) {
    let long = "a few words that keep going and going ".repeat(4);
    let b = open(cx, |s| {
        s.create_note("Short", "one line", Some((0., 0.))).unwrap();
        s.create_note("Long", &long, Some((400., 0.))).unwrap();
        s.create_note("Huge", &long.repeat(40), Some((800., 0.))).unwrap();
    });
    let heights: Vec<f32> =
        b.canvas.read_with(b.cx, |c, _| c.graph.nodes.iter().map(|n| n.rect.h).collect());
    assert!(heights[0] < heights[1], "{heights:?}");
    assert!(heights[1] < heights[2], "{heights:?}");
    assert!(heights[1] < card_text::MAX_NOTE_HEIGHT, "{heights:?}");
    assert!(heights[2] <= card_text::MAX_NOTE_HEIGHT, "a body past the cap is clipped, not grown");
}

#[gpui::test]
fn the_fitted_card_height_is_written_back_to_the_store(cx: &mut TestAppContext) {
    let b = open(cx, |s| {
        s.create_note("Short", "one line", Some((0., 0.))).unwrap();
    });
    let drawn = b.canvas.read_with(b.cx, |c, _| c.graph.nodes[0].rect.h);
    assert_ne!(drawn, NOTE_SIZE.1);
    assert_eq!(b.other.graph().unwrap().nodes[0].rect.h, drawn);
}

#[gpui::test]
fn a_label_repeated_around_a_node_is_hidden_unless_selected(cx: &mut TestAppContext) {
    let mut ids = Vec::new();
    let mut b = open(cx, |s| {
        for i in 0..5 {
            ids.push(s.create_note(&format!("n{i}"), "", Some((i as f32 * 300., 0.))).unwrap().id);
        }
        for (leaf, label) in [(1, "feature de"), (2, "feature de"), (3, "feature de"), (4, "resume")] {
            s.connect(&ids[0], &ids[leaf], Some(label)).unwrap();
        }
    });
    let labels = |b: &mut Bench| -> Vec<Option<String>> {
        b.canvas.read_with(b.cx, |c, _| c.curves().into_iter().map(|w| w.label).collect())
    };
    assert_eq!(labels(&mut b), [None, None, None, Some("resume".into())]);

    b.canvas.update(b.cx, |c, _| c.selection = BTreeSet::from([ids[1].clone()]));
    assert_eq!(
        labels(&mut b),
        [Some("feature de".into()), None, None, Some("resume".into())]
    );
}

#[gpui::test]
fn clicking_a_checkbox_toggles_its_task_without_selecting_or_editing(cx: &mut TestAppContext) {
    let mut id = None;
    let mut b = open(cx, |s| {
        id = Some(s.create_note("Todo", "- [ ] milk\n- [x] eggs", Some((100., 100.))).unwrap().id);
    });
    let id = id.unwrap();
    let body = |b: &Bench| b.other.node(&id).unwrap().unwrap().body;
    let progress = |b: &mut Bench| {
        b.canvas.read_with(b.cx, |c, _| c.layouts[&id].1.progress.map(|p| p.label()))
    };
    assert_eq!(progress(&mut b).as_deref(), Some("1/2"));

    // The first item's box: card padding in, under the one-line title.
    b.click(at(129., 168.), NONE);
    assert_eq!(body(&b), "- [x] milk\n- [x] eggs");
    assert_eq!(progress(&mut b).as_deref(), Some("2/2"));
    b.click(at(129., 190.), NONE);
    assert_eq!(body(&b), "- [x] milk\n- [ ] eggs");

    assert!(b.canvas.read_with(b.cx, |c, _| c.editing.is_none()));
    b.assert_selected(&[]);

    // Beside the box is ordinary card: the press selects, the body is untouched.
    b.click(at(200., 168.), NONE);
    b.assert_selected(&[&id]);
    assert_eq!(body(&b), "- [x] milk\n- [ ] eggs");
}

#[gpui::test]
fn a_fenced_block_adds_its_padding_and_language_row_to_the_card(cx: &mut TestAppContext) {
    let b = open(cx, |s| {
        s.create_note("Plain", "let a = 1;", Some((0., 0.))).unwrap();
        s.create_note("Bare", "```\nlet a = 1;\n```", Some((400., 0.))).unwrap();
        s.create_note("Rust", "```rust\nlet a = 1;\n```", Some((800., 0.))).unwrap();
    });
    let heights: Vec<f32> =
        b.canvas.read_with(b.cx, |c, _| c.graph.nodes.iter().map(|n| n.rect.h).collect());
    // Title 26 and card padding 2 x 21, then a gap of 10 and the body.
    assert_eq!(heights, [68. + 10. + 22., 68. + 10. + 10. + 17. + 10., 68. + 10. + 10. + 17. + 17. + 10.]);
}

/// A valid grayscale PNG of `w` x `h` black pixels.
fn png(w: u32, h: u32) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in bytes {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend((data.len() as u32).to_be_bytes());
        let body: Vec<u8> = kind.iter().chain(data).copied().collect();
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    }
    let mut header = Vec::new();
    header.extend(w.to_be_bytes());
    header.extend(h.to_be_bytes());
    header.extend([8, 0, 0, 0, 0]);
    let raw = vec![0u8; (h * (w + 1)) as usize];
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    let mut z = vec![0x78, 0x01, 0x01];
    z.extend((raw.len() as u16).to_le_bytes());
    z.extend((!(raw.len() as u16)).to_le_bytes());
    z.extend(&raw);
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn drawn_height(b: &mut Bench, id: &NodeId) -> f32 {
    b.canvas.read_with(b.cx, |c, _| c.node(id).unwrap().rect.h)
}

#[gpui::test]
fn an_image_card_is_as_tall_as_its_picture_and_a_caption_adds_to_it(cx: &mut TestAppContext) {
    let mut id = None;
    let mut b = open(cx, |s| {
        id = Some(s.create_image(&png(200, 100), "png", Some((100., 100.))).unwrap().id);
    });
    let id = id.unwrap();
    assert_eq!(drawn_height(&mut b, &id), 160., "320 wide at 2:1");

    b.other.update_text(&id, Some("Diagram"), None).unwrap();
    b.wait(450);
    assert_eq!(drawn_height(&mut b, &id), 160. + 16. + 22. + 16., "a one-line caption with its padding");

    b.click(at(150., 150.), NONE);
    b.drag(at(415., 300.), at(255., 300.));
    let rect = b.other.node(&id).unwrap().unwrap().rect;
    assert_eq!((rect.w, rect.h), (160., 80. + 54.), "resizing the width keeps the picture's shape");
}

#[gpui::test]
fn a_cover_adds_its_own_height_above_a_notes_text_and_goes_away_with_it(cx: &mut TestAppContext) {
    let mut id = None;
    let mut b = open(cx, |s| {
        id = Some(s.create_note("Book", "", Some((100., 100.))).unwrap().id);
    });
    let id = id.unwrap();
    let bare = drawn_height(&mut b, &id);
    let width = b.other.node(&id).unwrap().unwrap().rect.w;

    let picked = b.other.dir().join("cover.png");
    std::fs::write(&picked, png(200, 300)).unwrap();
    b.other.set_cover(&id, Some(&picked)).unwrap();
    b.wait(450);
    let band = width / crate::card_text::COVER_ASPECT;
    assert_eq!(drawn_height(&mut b, &id), bare + band, "a tall cover is a band, not its own shape");

    let wide = b.other.dir().join("wide.png");
    std::fs::write(&wide, png(400, 100)).unwrap();
    b.other.set_cover(&id, Some(&wide)).unwrap();
    b.wait(450);
    assert_eq!(drawn_height(&mut b, &id), bare + band, "a wide one is the same band: one shape everywhere");

    b.other.set_cover(&id, None).unwrap();
    b.wait(450);
    assert_eq!(drawn_height(&mut b, &id), bare);
}

/// A note open as a page on a board that holds a 200×100 picture.
fn edit_note_beside_a_picture(cx: &mut TestAppContext) -> (Bench<'_>, NodeId) {
    let mut id = None;
    let mut b = open(cx, |s| {
        s.create_image(&png(200, 100), "png", Some((600., 100.))).unwrap();
        id = Some(s.create_note("Trip", "", Some((100., 100.))).unwrap().id);
    });
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("enter");
    b.settle(OPEN);
    (b, id.unwrap())
}

fn tray_highlight(b: &mut Bench) -> Option<usize> {
    b.canvas.read_with(b.cx, |c, cx| c.editing.as_ref().unwrap().body.read(cx).tray_highlighted())
}

#[gpui::test]
fn add_cover_sits_in_the_pages_corner_with_its_icon_on_the_title(cx: &mut TestAppContext) {
    let (mut b, _) = edit_note_beside_a_picture(cx);
    b.wait(50);
    let add = b.cx.debug_bounds("cover-add").expect("Add cover is drawn");
    let page = b.canvas.read_with(b.cx, |c, cx| c.editing.as_ref().unwrap().body.read(cx).page_bounds());
    let left = add.left() - page.left();
    let top = add.top() - page.top();
    assert!((left - top).abs() < px(0.5), "as far in from the top as from the left: {left:?} {top:?}");
    let radius = f32::from(left) + f32::from(add.size.height) / 2.0;
    assert!((radius - crate::block_editor::PAGE_RADIUS).abs() < 0.5, "concentric with the page's corner");
}

#[gpui::test]
fn the_cover_tray_tries_a_picture_in_the_strip_and_a_click_keeps_it(cx: &mut TestAppContext) {
    let (mut b, id) = edit_note_beside_a_picture(cx);
    b.wait(50);
    let add = b.cx.debug_bounds("cover-add").unwrap();
    b.click(add.center(), NONE);
    b.wait(50);
    let shape = |r: Bounds<Pixels>| f32::from(r.size.width) / f32::from(r.size.height);
    let open = b.cx.debug_bounds("cover-strip").expect("the strip opens before anything is picked");
    assert!((shape(open) - crate::card_text::COVER_ASPECT).abs() < 0.01, "already the cover's shape");
    let tile = b.cx.debug_bounds("cover-tile 0").expect("the board's picture is offered first");
    b.cx.simulate_mouse_move(tile.center(), None, NONE);
    assert_eq!(tray_highlight(&mut b), Some(0), "pointing at a picture tries it in the strip");
    assert!(b.other.node(&id).unwrap().unwrap().cover.is_none(), "trying is not keeping");
    b.click(tile.center(), NONE);
    b.wait(50);
    assert!(b.cx.debug_bounds("cover-tray").is_none(), "picking closes the tray");
    let cover = b.other.node(&id).unwrap().unwrap().cover.expect("the picture is the cover");
    assert_eq!(std::fs::read(cover).unwrap(), png(200, 100));
    b.wait(50);
    let kept = b.cx.debug_bounds("cover-strip").expect("the cover is drawn");
    assert_eq!(kept.size, open.size, "a 2:1 picture keeps the strip's shape, cropped like its card");
}

#[gpui::test]
fn escape_closes_the_cover_tray_and_leaves_the_note_bare(cx: &mut TestAppContext) {
    let (mut b, id) = edit_note_beside_a_picture(cx);
    b.wait(50);
    let add = b.cx.debug_bounds("cover-add").unwrap();
    b.click(add.center(), NONE);
    b.wait(50);
    // One key at a time, as a hand presses them.
    for key in ["right", "right"] {
        b.cx.simulate_keystrokes(key);
        b.wait(16);
    }
    assert_eq!(tray_highlight(&mut b), Some(1), "the arrows walk the tray");
    b.cx.simulate_keystrokes("escape");
    assert!(b.cx.debug_bounds("cover-tray").is_none());
    assert!(b.cx.debug_bounds("cover-strip").is_none(), "no strip without a cover");
    assert!(b.canvas.read_with(b.cx, |c, _| c.editing.is_some()), "escape closed only the tray");
    assert!(b.other.node(&id).unwrap().unwrap().cover.is_none());
}

#[gpui::test]
fn enter_in_the_cover_tray_keeps_a_color(cx: &mut TestAppContext) {
    let (mut b, id) = edit_note_beside_a_picture(cx);
    b.wait(50);
    let add = b.cx.debug_bounds("cover-add").unwrap();
    b.click(add.center(), NONE);
    b.wait(50);
    // The board's one picture, then down to the colors' row.
    for key in ["right", "down"] {
        b.cx.simulate_keystrokes(key);
        b.wait(16);
    }
    assert_eq!(tray_highlight(&mut b), Some(1), "down from the board's row lands on the colors");
    b.cx.simulate_keystrokes("enter");
    b.wait(50);
    let cover = b.other.node(&id).unwrap().unwrap().cover.expect("the color is the cover");
    let aspect = brain_core::image_aspect(&cover).unwrap();
    assert!((aspect - crate::cover_colors::ASPECT).abs() < 0.01);
}

#[gpui::test]
fn a_file_card_holds_a_placeholder_then_fits_its_thumbnail_up_to_a_square(cx: &mut TestAppContext) {
    let mut id = None;
    let mut b = open(cx, |s| {
        let path = s.dir().join("notes.txt");
        std::fs::write(&path, "hello").unwrap();
        id = Some(s.create_file(&path, Some((100., 100.))).unwrap().id);
    });
    let id = id.unwrap();
    // Separator, the one-line title in its padding, the button row and the bottom padding.
    let footer = 5. + (21. + 26. + 21.) + 54. + 21.;
    assert_eq!(drawn_height(&mut b, &id), 240. / 1.6 + footer);

    let finish = |b: &mut Bench, w, h| {
        b.other.recapture(&id).unwrap();
        assert_eq!(b.other.claim_capture().unwrap().map(|(claimed, _)| claimed), Some(id.clone()));
        let thumb = b.other.shot_path(&id, "png");
        std::fs::write(&thumb, png(w, h)).unwrap();
        b.other.finish_capture(&id, Ok(Some(thumb)), None, None).unwrap();
        b.wait(450);
    };
    finish(&mut b, 100, 50);
    assert_eq!(drawn_height(&mut b, &id), 120. + footer, "a wide thumbnail keeps its shape");
    finish(&mut b, 100, 300);
    assert_eq!(drawn_height(&mut b, &id), 240. + footer, "a tall page is cut to a square");
}

#[gpui::test]
fn a_tweet_card_has_no_picture_and_is_as_tall_as_its_text_up_to_a_clip(cx: &mut TestAppContext) {
    let mut id = None;
    let mut b = open(cx, |s| {
        id = Some(s.create_link("https://x.com/jack/status/20", None, "", Some((100., 100.))).unwrap().id);
    });
    let id = id.unwrap();
    let finish = |b: &mut Bench, text: Option<&str>| {
        b.other.recapture(&id).unwrap();
        b.other.claim_capture().unwrap();
        b.other.finish_capture(&id, Ok(None), Some("jack on X"), text).unwrap();
        b.wait(450);
    };
    // The one-line title in its padding, the button row and the bottom padding: no picture, no separator.
    let bare = (21. + 26. + 21.) + 54. + 21.;
    finish(&mut b, None);
    assert_eq!(drawn_height(&mut b, &id), bare);

    finish(&mut b, Some("just setting up my twttr"));
    assert_eq!(drawn_height(&mut b, &id), bare + 10. + 22., "one line of text under the title");

    let long = vec!["a line of a long thread"; 40].join("\n");
    finish(&mut b, Some(&long));
    assert_eq!(drawn_height(&mut b, &id), bare + 10. + 7. * 22. + 6. * 10., "clipped like a note body: seven paragraphs and their gaps fit in ten lines");
    assert_eq!(b.other.node(&id).unwrap().unwrap().body, "", "the text is never the annotation");
}

#[gpui::test]
fn a_link_card_keeps_a_wide_picture_whole_and_cuts_a_tall_one_to_a_square(cx: &mut TestAppContext) {
    let mut id = None;
    let mut b = open(cx, |s| {
        id = Some(s.create_link("https://example.com/paper.pdf", None, "", Some((100., 100.))).unwrap().id);
    });
    let id = id.unwrap();
    // Separator, the one-line title in its padding, the button row and the bottom padding.
    let footer = 5. + (21. + 26. + 21.) + 54. + 21.;
    let finish = |b: &mut Bench, w, h| {
        b.other.recapture(&id).unwrap();
        b.other.claim_capture().unwrap();
        let shot = b.other.shot_path(&id, "png");
        std::fs::write(&shot, png(w, h)).unwrap();
        b.other.finish_capture(&id, Ok(Some(shot)), None, None).unwrap();
        b.wait(450);
    };
    finish(&mut b, 1280, 800);
    assert_eq!(drawn_height(&mut b, &id), 200. + footer, "a page capture keeps its shape");
    finish(&mut b, 100, 300);
    assert_eq!(drawn_height(&mut b, &id), 320. + footer, "a tall first page is cut to a square");
}

#[gpui::test]
fn a_file_s_title_is_all_there_is_to_edit_and_enter_ends_the_edit(cx: &mut TestAppContext) {
    let mut id = None;
    let mut b = open(cx, |s| {
        let path = s.dir().join("notes.txt");
        std::fs::write(&path, "hello").unwrap();
        id = Some(s.create_file(&path, Some((100., 100.))).unwrap().id);
    });
    let id = id.unwrap();
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("enter");
    b.cx.simulate_input("Minutes");
    b.cx.simulate_keystrokes("enter");
    assert!(b.canvas.read_with(b.cx, |c, _| c.editing.is_none()));
    let node = b.other.node(&id).unwrap().unwrap();
    assert_eq!((node.title.as_str(), node.body.as_str()), ("Minutes", ""), "typing replaces the name");
}

#[gpui::test]
fn exporting_a_selected_group_writes_only_what_it_frames_under_its_name(cx: &mut TestAppContext) {
    let mut group = None;
    let mut b = open(cx, |s| {
        let (a, _) = two_notes(s);
        s.create_note("Elsewhere", "", Some((100., 600.))).unwrap();
        let rect = brain_core::group_rect_around(&[s.node(&a).unwrap().unwrap().rect]).unwrap();
        group = Some(s.create_group("Reading", rect).unwrap().id);
    });
    let group = group.unwrap();
    let out = tempfile::tempdir().unwrap();
    b.canvas.update_in(b.cx, |c, window, cx| {
        c.reveal = |_, _| {};
        c.selection = BTreeSet::from([group.clone()]);
        c.export(Export::Markdown, window, cx);
    });
    assert!(b.cx.did_prompt_for_paths(), "asks where to put it");
    b.cx.simulate_path_prompt_response(|_| Some(vec![out.path().to_owned()]));
    b.cx.run_until_parked();

    let folder = out.path().join("Reading");
    let mut written: Vec<String> = std::fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    written.sort();
    assert_eq!(written, ["A.md", "Reading.canvas"]);
}

#[gpui::test]
fn a_file_moved_on_disk_shows_as_missing_and_cmd_click_finds_it_again(cx: &mut TestAppContext) {
    let mut id = None;
    let mut b = open(cx, |s| {
        let path = s.dir().join("notes.txt");
        std::fs::write(&path, "hello").unwrap();
        id = Some(s.create_file(&path, Some((100., 100.))).unwrap().id);
    });
    let id = id.unwrap();
    let missing = |b: &mut Bench| b.canvas.read_with(b.cx, |c, _| c.missing.contains(&id));
    let (old, new) = (b.other.dir().join("notes.txt"), b.other.dir().join("moved.txt"));
    assert!(!missing(&mut b));

    std::fs::rename(&old, &new).unwrap();
    b.wait(450);
    assert!(missing(&mut b), "noticed without the database changing");

    b.click(at(150., 150.), SECONDARY);
    assert!(b.cx.did_prompt_for_paths(), "cmd-click asks where the file went");
    b.cx.simulate_path_prompt_response(|_| Some(vec![new.clone()]));
    b.cx.run_until_parked();
    let node = b.other.node(&id).unwrap().unwrap();
    assert_eq!((node.title.as_str(), &node.kind), ("moved.txt", &NodeKind::File { path: new.clone(), shot: Shot::Pending }));
    assert!(!missing(&mut b));

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(b.other.node(&id).unwrap().unwrap().title, "notes.txt", "undo points it back");
    assert!(missing(&mut b));
}

fn kinds(b: &Bench) -> Vec<NodeKind> {
    b.other.graph().unwrap().nodes.into_iter().map(|n| n.kind).collect()
}

#[gpui::test]
fn cmd_v_with_image_bytes_creates_a_ready_image_at_its_own_shape(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    let image = Image { format: ImageFormat::Png, bytes: png(200, 100), id: 1 };
    b.cx.write_to_clipboard(ClipboardItem::new_image(&image));
    b.cx.simulate_mouse_move(at(400., 300.), None, NONE);
    b.cx.simulate_keystrokes("secondary-v");

    let node = b.other.graph().unwrap().nodes.remove(0);
    let NodeKind::Image { url: None, shot: Shot::Ready { path, aspect } } = &node.kind else {
        panic!("not a ready pasted image: {:?}", node.kind);
    };
    assert_eq!(*aspect, 2.0);
    assert_eq!(std::fs::read(path).unwrap(), png(200, 100), "the bytes were copied into the data dir");
    assert_eq!((node.rect.w, node.rect.h), (320., 160.));
    assert_eq!(drawn_height(&mut b, &node.id), 160.);
    b.assert_selected(&[&node.id]);
}

#[gpui::test]
fn cmd_v_with_an_image_url_queues_a_download_and_any_other_url_is_a_link(cx: &mut TestAppContext) {
    let b = open(cx, |_| {});
    for url in ["https://example.com/cat.png?w=200", "https://example.com/cats"] {
        b.cx.write_to_clipboard(ClipboardItem::new_string(url.into()));
        b.cx.simulate_keystrokes("secondary-v");
    }
    assert_eq!(
        kinds(&b),
        [
            NodeKind::Image { url: Some("https://example.com/cat.png?w=200".into()), shot: Shot::Pending },
            NodeKind::Link { url: "https://example.com/cats".into(), shot: Shot::Pending },
        ]
    );
}

#[gpui::test]
fn dropped_files_land_side_by_side_pictures_as_images_and_the_rest_as_files(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    let picture = b._dir.path().join("diagram.png");
    let text = b._dir.path().join("notes.txt");
    std::fs::write(&picture, png(200, 100)).unwrap();
    std::fs::write(&text, "hello").unwrap();

    let position = at(300., 200.);
    let paths = gpui::ExternalPaths(vec![picture, text.clone()].into());
    b.cx.simulate_event(FileDropEvent::Entered { position, paths });
    b.cx.simulate_event(FileDropEvent::Submit { position });

    let nodes = b.other.graph().unwrap().nodes;
    let [image, file] = &nodes[..] else { panic!("expected two nodes, got {nodes:?}") };
    assert!(matches!(image.kind, NodeKind::Image { url: None, shot: Shot::Ready { aspect: 2.0, .. } }));
    assert_eq!(file.kind, NodeKind::File { path: text, shot: Shot::Pending });
    assert_eq!(file.title, "notes.txt");
    assert_eq!((image.rect.x, image.rect.y, image.rect.w), (300., 200., 320.));
    assert_eq!((file.rect.x, file.rect.y), (300. + 320. + 40., 200.));
    b.assert_selected(&[&image.id, &file.id]);
}

/// The one picture a stored note body shows, checked to be the note's own file.
fn body_picture(b: &Bench, note: &NodeId) -> PathBuf {
    let body = stored_text(b).1;
    let start = body.find("![](<").expect("a picture in the body") + 5;
    let path = PathBuf::from(&body[start..body[start..].find(">)").unwrap() + start]);
    assert!(path.starts_with(b._dir.path().join("shots")), "{path:?} is in the data dir");
    assert!(path.file_name().unwrap().to_string_lossy().starts_with(&format!("{note}.")));
    path
}

#[gpui::test]
fn cmd_v_with_a_picture_in_a_note_puts_it_in_the_body_not_on_the_canvas(cx: &mut TestAppContext) {
    let mut b = edit_note(cx, "first");
    let note = b.other.graph().unwrap().nodes[0].id.clone();
    let image = Image { format: ImageFormat::Png, bytes: png(200, 100), id: 1 };
    b.cx.write_to_clipboard(ClipboardItem::new_image(&image));
    b.cx.simulate_keystrokes("secondary-v");
    b.cx.simulate_input("after");
    b.cx.simulate_keystrokes("escape");

    assert_eq!(b.other.graph().unwrap().nodes.len(), 1, "no image node was made");
    let path = body_picture(&b, &note);
    assert_eq!(stored_text(&b).1, format!("first\n\n![](<{}>)\n\nafter", path.display()));
    assert_eq!(std::fs::read(&path).unwrap(), png(200, 100));
    b.other.delete_node(&note).unwrap();
    b.other.purge_orphan_shots().unwrap();
    assert!(path.exists(), "kept while its note is in the trash");
}

/// A file dragged in from Finder: the window sees only drop events, no plain
/// mouse moves.
fn drop_files(b: &mut Bench, paths: Vec<PathBuf>, position: Point<Pixels>) {
    let paths = gpui::ExternalPaths(paths.into());
    b.cx.simulate_event(FileDropEvent::Entered { position, paths });
    b.cx.simulate_event(FileDropEvent::Pending { position });
    b.cx.simulate_event(FileDropEvent::Submit { position });
}

#[gpui::test]
fn a_picture_dropped_on_a_note_being_typed_in_goes_in_its_body(cx: &mut TestAppContext) {
    let mut b = edit_note(cx, "");
    let note = b.other.graph().unwrap().nodes[0].id.clone();
    b.cx.simulate_input("first");
    let picture = b._dir.path().join("diagram.png");
    std::fs::write(&picture, png(200, 100)).unwrap();
    let row = b.canvas.read_with(b.cx, |c, cx| c.editing.as_ref().unwrap().body.read(cx).row_bounds(0));
    drop_files(&mut b, vec![picture], row.center());
    b.cx.simulate_keystrokes("escape");

    assert_eq!(b.other.graph().unwrap().nodes.len(), 1, "no image node was made");
    let path = body_picture(&b, &note);
    assert_eq!(stored_text(&b).1, format!("first\n\n![](<{}>)", path.display()));
}

#[gpui::test]
fn a_file_dropped_on_the_canvas_right_after_a_key_press_still_lands(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.cx.simulate_keystrokes("escape");
    let text = b._dir.path().join("notes.txt");
    std::fs::write(&text, "hello").unwrap();
    drop_files(&mut b, vec![text.clone()], at(300., 200.));
    assert_eq!(kinds(&b), [NodeKind::File { path: text, shot: Shot::Pending }]);
}

/// Two one-line notes side by side and a group framing both.
fn framed_pair(store: &Store) -> (NodeId, NodeId, NodeId) {
    let a = store.create_note("A", "", Some((100., 300.))).unwrap();
    let b = store.create_note("B", "", Some((500., 300.))).unwrap();
    let frame = store.create_group("Pair", Rect { x: 76., y: 244., w: 728., h: 148. }).unwrap();
    (a.id, b.id, frame.id)
}

fn stored_rect(b: &Bench, id: &NodeId) -> (f32, f32, f32, f32) {
    let r = b.other.node(id).unwrap().unwrap().rect;
    (r.x, r.y, r.w, r.h)
}

#[gpui::test]
fn cmd_g_frames_the_selection_and_typing_names_the_group(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, bb) = ids.unwrap();
    b.cx.simulate_keystrokes("secondary-a secondary-g");
    b.cx.simulate_input("Plans");
    b.cx.simulate_keystrokes("enter");

    let nodes = b.other.graph().unwrap().nodes;
    let group = nodes.iter().find(|n| n.kind == NodeKind::Group).expect("a group was created");
    assert_eq!(group.title, "Plans");
    // Around the two 68-tall notes: 24 on the sides and bottom, 56 on top.
    assert_eq!(stored_rect(&b, &group.id), (76., 44., 728., 148.));
    b.assert_selected(&[&group.id]);

    let order: Vec<NodeId> =
        b.canvas.read_with(b.cx, |c, _| c.graph.nodes.iter().map(|n| n.id.clone()).collect());
    assert_eq!(order, [group.id.clone(), a.clone(), bb], "the frame sits under its notes");
    b.click(at(150., 130.), NONE);
    b.assert_selected(&[&a]);
}

#[gpui::test]
fn a_group_moves_with_its_children_by_the_header_and_its_body_is_canvas(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(framed_pair(s)));
    let (a, bb, frame) = ids.unwrap();

    b.drag(at(300., 260.), at(350., 290.));
    assert_eq!(stored_rect(&b, &frame), (126., 274., 728., 148.));
    assert_eq!(stored_rect(&b, &a), (150., 330., 280., 68.));
    assert_eq!(stored_rect(&b, &bb), (550., 330., 280., 68.));
    b.assert_selected(&[&frame]);

    // Between the notes, inside the frame: a marquee starts, the frame stays put.
    b.press(at(490., 360.), NONE, 1);
    b.cx.simulate_mouse_move(at(560., 370.), MouseButton::Left, NONE);
    b.assert_selected(&[&bb]);
    b.release(at(560., 370.));
    assert_eq!(stored_rect(&b, &frame), (126., 274., 728., 148.));

    // A marquee takes the frame only once it encloses all of it.
    b.press(at(100., 250.), NONE, 1);
    b.cx.simulate_mouse_move(at(700., 450.), MouseButton::Left, NONE);
    b.assert_selected(&[&a, &bb]);
    b.cx.simulate_mouse_move(at(900., 450.), MouseButton::Left, NONE);
    b.assert_selected(&[&a, &bb, &frame]);
    b.release(at(900., 450.));

    b.double_click(at(490., 410.));
    assert_eq!(b.titles(), ["A", "B", "Pair", ""], "a double-click in the frame writes a note there");
}

#[gpui::test]
fn a_group_resizes_both_ways_and_deleting_it_keeps_its_children(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(framed_pair(s)));
    let (a, _, frame) = ids.unwrap();

    b.click(at(300., 260.), NONE);
    b.assert_selected(&[&frame]);
    b.drag(at(798., 386.), at(848., 446.));
    assert_eq!(stored_rect(&b, &frame), (76., 244., 778., 208.));
    assert_eq!(stored_rect(&b, &a), (100., 300., 280., 68.), "resizing the frame moves nothing");

    b.cx.simulate_keystrokes("backspace");
    assert_eq!(b.titles(), ["A", "B"]);
}

#[gpui::test]
fn a_group_made_before_its_note_was_fitted_still_frames_it(cx: &mut TestAppContext) {
    let body = "A note long enough to wrap onto many lines. ".repeat(8);
    let b = open(cx, |s| {
        let note = s.create_note("Long", &body, Some((0.0, 0.0))).unwrap();
        s.create_group("Frame", brain_core::group_rect_around(&[note.rect]).unwrap()).unwrap();
    });
    let g = b.other.graph().unwrap();
    let (group, note) = (&g.nodes[1], &g.nodes[0]);
    assert!(note.rect.h > 180.0, "the note was fitted to its text: {:?}", note.rect);
    assert!(group.frames(note), "{:?} still frames {:?}", group.rect, note.rect);
    assert_eq!(group.rect.y + group.rect.h, note.rect.y + note.rect.h + brain_core::GROUP_PAD);
}

const FREE: Modifiers = Modifiers { control: true, ..NONE };

/// `framed_pair` and a loose note C to the right of the frame.
fn pair_and_loose(store: &Store) -> (NodeId, NodeId, NodeId) {
    let (a, _, frame) = framed_pair(store);
    let c = store.create_note("C", "", Some((900., 300.))).unwrap().id;
    (a, frame, c)
}

#[gpui::test]
fn a_card_dropped_half_out_of_a_group_joins_it_and_one_undo_takes_both_back(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(pair_and_loose(s)));
    let (_, frame, c) = ids.unwrap();

    drag_with(&mut b, at(950., 330.), at(750., 330.), FREE);
    assert_eq!(stored_rect(&b, &c), (700., 300., 280., 68.));
    assert_eq!(stored_rect(&b, &frame), (76., 244., 928., 148.));

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(stored_rect(&b, &c), (900., 300., 280., 68.));
    assert_eq!(stored_rect(&b, &frame), (76., 244., 728., 148.));

    b.cx.simulate_keystrokes("secondary-shift-z");
    drag_with(&mut b, at(300., 260.), at(300., 360.), FREE);
    assert_eq!(stored_rect(&b, &c), (700., 400., 280., 68.), "it moves with its group");
}

#[gpui::test]
fn passing_over_a_group_or_leaving_it_does_not_change_its_frame(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(pair_and_loose(s)));
    let (a, frame, _) = ids.unwrap();
    let before = stored_rect(&b, &frame);

    b.press(at(950., 330.), NONE, 1);
    b.cx.simulate_mouse_move(at(750., 330.), MouseButton::Left, FREE);
    b.cx.simulate_mouse_move(at(750., 700.), MouseButton::Left, FREE);
    b.release(at(750., 700.));
    assert_eq!(stored_rect(&b, &frame), before);

    // Just past the bottom edge: the card still overlaps the frame.
    drag_with(&mut b, at(150., 330.), at(150., 400.), FREE);
    assert_eq!(stored_rect(&b, &a), (100., 370., 280., 68.));
    assert_eq!(stored_rect(&b, &frame), before);
}

#[gpui::test]
fn clicking_a_card_that_pokes_out_of_a_group_leaves_the_frame_alone(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| {
        let (a, _, frame) = framed_pair(s);
        s.set_rect(&a, Rect { x: 100., y: 350., w: 280., h: 68. }).unwrap();
        ids = Some(frame);
    });
    let frame = ids.unwrap();
    b.click(at(150., 380.), NONE);
    assert_eq!(stored_rect(&b, &frame), (76., 244., 728., 148.));
}

#[gpui::test]
fn a_drop_finds_its_group_on_a_zoomed_canvas(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(pair_and_loose(s)));
    let (_, frame, _) = ids.unwrap();
    b.canvas.update(b.cx, |c, _| c.camera.zoom = 0.5);
    let on = |b: &mut Bench, x, y| b.canvas.read_with(b.cx, |c, _| c.camera.to_screen(World { x, y }));
    let (from, to) = (on(&mut b, 950., 330.), on(&mut b, 750., 330.));
    drag_with(&mut b, from, to, FREE);
    assert_eq!(stored_rect(&b, &frame), (76., 244., 928., 148.));
}

#[gpui::test]
fn a_drop_on_a_group_deleted_meanwhile_only_moves_the_card(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(pair_and_loose(s)));
    let (_, frame, c) = ids.unwrap();
    b.press(at(950., 330.), NONE, 1);
    b.cx.simulate_mouse_move(at(750., 330.), MouseButton::Left, FREE);
    b.other.delete_node(&frame).unwrap();
    b.wait(1000);
    b.release(at(750., 330.));
    assert_eq!(stored_rect(&b, &c), (700., 300., 280., 68.));
    assert_eq!(b.titles(), ["A", "B", "C"]);
}

#[gpui::test]
fn a_group_lights_up_while_a_card_is_over_it_with_what_would_join(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| {
        let (a, frame, c) = pair_and_loose(s);
        // Small enough to end up whole inside the grown frame, which ends at 1004.
        let near = s.create_group("Near", Rect { x: 820., y: 250., w: 160., h: 80. }).unwrap().id;
        ids = Some((a, frame, c, near));
    });
    let (a, frame, c, near) = ids.unwrap();
    let targets = |b: &mut Bench| {
        b.canvas.read_with(b.cx, |canvas, _| {
            let landing = canvas.landing();
            [&a, &frame, &c, &near].map(|id| canvas.is_target(id, landing.as_ref()))
        })
    };

    b.press(at(1050., 350.), NONE, 1);
    assert_eq!(targets(&mut b), [false; 4], "a press is not a drag yet");
    b.cx.simulate_mouse_move(at(1050., 600.), MouseButton::Left, FREE);
    assert_eq!(targets(&mut b), [false; 4]);
    assert_eq!(spotlit(&mut b).unwrap(), ["C"]);

    // C ends up at x 650 to 930 with the pointer at 800, inside the frame.
    b.cx.simulate_mouse_move(at(800., 350.), MouseButton::Left, FREE);
    assert_eq!(targets(&mut b), [false, true, false, false], "Near ends past the new edge, 954");
    let mut lit = spotlit(&mut b).unwrap();
    lit.sort();
    assert_eq!(lit, ["A", "B", "C", "Pair"]);

    b.cx.simulate_mouse_move(at(1050., 600.), MouseButton::Left, FREE);
    assert_eq!(targets(&mut b), [false; 4], "it goes out when the pointer leaves");
    b.release(at(1050., 600.));

    // Held nearer its left edge, C reaches 980 and the frame 1004: Near joins.
    b.press(at(920., 600.), NONE, 1);
    b.cx.simulate_mouse_move(at(720., 350.), MouseButton::Left, FREE);
    assert_eq!(targets(&mut b), [false, true, false, true]);
    assert!(spotlit(&mut b).unwrap().contains(&"Near".to_owned()));
    b.release(at(720., 350.));
    assert_eq!(targets(&mut b), [false; 4], "nothing stays lit after the drop");
}

#[gpui::test]
fn nudging_cards_of_two_groups_together_leaves_both_frames_alone(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| {
        s.create_note("A", "", Some((100., 300.))).unwrap();
        let bb = s.create_note("B", "", Some((700., 300.))).unwrap().id;
        let x = s.create_group("X", Rect { x: 76., y: 244., w: 328., h: 148. }).unwrap().id;
        let y = s.create_group("Y", Rect { x: 676., y: 244., w: 328., h: 148. }).unwrap().id;
        ids = Some((bb, x, y));
    });
    let (bb, x, y) = ids.unwrap();
    b.click(at(150., 330.), NONE);
    b.click(at(750., 330.), SHIFT);
    drag_with(&mut b, at(150., 330.), at(150., 340.), FREE);
    assert_eq!(stored_rect(&b, &bb), (700., 310., 280., 68.), "both moved");
    assert_eq!(stored_rect(&b, &x), (76., 244., 328., 148.));
    assert_eq!(stored_rect(&b, &y), (676., 244., 328., 148.));
}

fn zen(b: &mut Bench) -> &'static str {
    b.canvas.read_with(b.cx, |c, _| match c.zen {
        Zen::Closed => "closed",
        Zen::Opening { .. } => "opening",
        Zen::Open => "open",
        Zen::Closing { .. } => "closing",
    })
}

fn title_bounds(b: &mut Bench) -> Bounds<Pixels> {
    b.canvas.read_with(b.cx, |c, cx| c.editing.as_ref().unwrap().body.read(cx).title_bounds())
}

/// Where the title row sits in the open page of the 1920 by 1080 test window:
/// 45 em of text and the page's padding, centered, under the top bar, and
/// under the row "Add cover" sits on (26 more: 22 tall, 10 above the title,
/// 6 into the page's padding).
fn page_title() -> Bounds<Pixels> {
    Bounds::new(at(601., 140.), size(px(691.), px(35.)))
}

#[gpui::test]
fn a_new_note_opens_as_a_page_and_escape_shrinks_it_back_into_its_card(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.double_click(at(300., 200.));
    assert_eq!(zen(&mut b), "opening");
    b.cx.simulate_input("Ownership");
    b.settle(OPEN);
    assert_eq!(zen(&mut b), "open");
    assert_eq!(title_bounds(&mut b), page_title(), "the title is typed in the page, not in the card");

    b.cx.simulate_keystrokes("enter");
    b.cx.simulate_input("moves");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(zen(&mut b), "closing");
    assert_eq!(stored_text(&b), ("Ownership".into(), "moves".into()), "saved before it shrinks");
    assert!(b.canvas.read_with(b.cx, |c, _| c.editing.is_some()), "the edit ends with the shrink");

    b.settle(CLOSE);
    assert_eq!(zen(&mut b), "closed");
    assert!(b.canvas.read_with(b.cx, |c, _| c.editing.is_none()));
    assert_eq!(stored_text(&b), ("Ownership".into(), "moves".into()));
    assert_eq!(b.selected().len(), 1);
}

#[gpui::test]
fn a_blank_note_fades_out_where_it_stands_and_is_deleted_when_it_is_gone(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.double_click(at(300., 200.));
    b.cx.simulate_keystrokes("escape");
    // (exit, card hidden, ring, presence) now.
    let look = |b: &mut Bench| {
        b.canvas.read_with(b.cx, |c, cx| {
            let now = cx.background_executor().now();
            let exit = match c.zen {
                Zen::Closing { exit, .. } => Some(exit),
                _ => None,
            };
            (exit, c.paged_node().is_some(), c.zen.ring(now), c.zen.presence(now))
        })
    };
    assert_eq!(look(&mut b), (Some(Exit::Discard), true, 0.0, 1.0));
    b.wait(100);
    let (exit, hidden, ring, presence) = look(&mut b);
    assert_eq!((exit, hidden, ring), (Some(Exit::Discard), true, 0.0));
    assert!(0.0 < presence && presence < 1.0, "fading: {presence}");
    assert_eq!(b.titles(), [""], "the note is deleted once the sheet is gone");
    b.settle(CLOSE);
    assert_eq!(zen(&mut b), "closed");
    assert_eq!(b.titles(), Vec::<String>::new());
}

#[gpui::test]
fn a_note_with_text_goes_home_with_its_ring(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.double_click(at(300., 200.));
    b.settle(OPEN);
    b.cx.simulate_input("Kept");
    b.cx.simulate_keystrokes("escape");
    let exit = b.canvas.read_with(b.cx, |c, _| match c.zen {
        Zen::Closing { exit, .. } => exit,
        _ => panic!("the page is not closing"),
    });
    assert_eq!(exit, Exit::Home);
    b.settle(CLOSE);
    assert_eq!(b.titles(), ["Kept"]);
}

#[gpui::test]
fn escape_while_the_page_is_still_growing_shrinks_it_from_where_it_stood(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.double_click(at(300., 200.));
    b.cx.simulate_input("Quick");
    b.wait(20);
    b.cx.simulate_keystrokes("escape");
    let from = b.canvas.read_with(b.cx, |c, _| match c.zen {
        Zen::Closing { from, .. } => from,
        _ => panic!("the page is not closing"),
    });
    assert!(0.0 < from && from < 1.0, "it was {from} open");
    b.settle(CLOSE);
    assert_eq!(zen(&mut b), "closed");
    assert_eq!(b.titles(), ["Quick"]);
}

#[gpui::test]
fn a_press_on_the_backdrop_saves_and_closes_and_the_canvas_under_it_is_inert(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("enter");
    b.settle(OPEN);
    b.cx.simulate_input("mine");

    b.cx.simulate_event(ScrollEvent {
        position: at(300., 600.),
        delta: gpui::ScrollDelta::Pixels(at(10., 25.)),
        ..Default::default()
    });
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.camera), Camera::default(), "scrolling does not pan");

    // Over note B, left of the page.
    b.click(at(550., 150.), NONE);
    assert_eq!(zen(&mut b), "closing");
    assert_eq!(b.other.node(&a).unwrap().unwrap().body, "mine");
    b.assert_selected(&[&a]);
    b.settle(CLOSE);
    assert_eq!(zen(&mut b), "closed");
    assert!(b.canvas.read_with(b.cx, |c, _| c.editing.is_none()));
    b.assert_selected(&[&a]);
}

#[gpui::test]
fn the_page_s_text_is_full_size_whatever_the_zoom(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        s.create_note("Hello", "world", Some((100., 100.))).unwrap();
    });
    b.canvas.update(b.cx, |c, cx| {
        c.camera.zoom = 0.5;
        cx.notify();
    });
    b.click(at(100., 100.), NONE);
    b.cx.simulate_keystrokes("enter");
    b.settle(OPEN);
    assert_eq!(title_bounds(&mut b), page_title(), "a title line is 35 tall, not the card's 13");
    let row = b.canvas.read_with(b.cx, |c, cx| c.editing.as_ref().unwrap().body.read(cx).row_bounds(0));
    assert_eq!(row, Bounds::new(at(601., 180.), size(px(691.), px(43.))));
}

#[gpui::test]
fn a_note_deleted_elsewhere_while_its_page_is_open_closes_the_page(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("enter");
    b.settle(OPEN);
    b.other.delete_node(&a).unwrap();
    b.wait(450);
    assert_eq!(zen(&mut b), "closed");
    assert!(b.canvas.read_with(b.cx, |c, _| c.editing.is_none()));
    assert_eq!(b.titles(), ["B"]);
}

#[gpui::test]
fn cmd_k_and_cmd_g_close_the_page_at_once_and_save(cx: &mut TestAppContext) {
    let mut b = edit_note(cx, "");
    b.cx.simulate_input("typed");
    b.cx.simulate_keystrokes("secondary-k");
    assert_eq!(zen(&mut b), "closed");
    assert!(b.canvas.read_with(b.cx, |c, _| c.palette.is_some() && c.editing.is_none()));
    assert_eq!(stored_text(&b), ("Hello".into(), "typed".into()));

    b.cx.simulate_keystrokes("escape enter");
    b.cx.simulate_input("re");
    b.cx.simulate_keystrokes("secondary-g");
    assert_eq!(zen(&mut b), "closed", "the group's name is edited in its frame");
    let nodes = b.other.graph().unwrap().nodes;
    assert_eq!(nodes[0].body, "retyped");
    assert_eq!(nodes[1].kind, NodeKind::Group);
    assert!(b.canvas.read_with(b.cx, |c, _| c.editing.as_ref().is_some_and(|e| e.id == nodes[1].id)));
}

#[gpui::test]
fn the_bars_give_way_to_the_open_page_and_return_when_it_closes(cx: &mut TestAppContext) {
    let mut b = edit_note(cx, "");
    // Where the Activity button sits while the bars show: the second tray.
    let trays = b.canvas.read_with(b.cx, |c, _| c.trays_bounds.get());
    let button = trays.origin + point(px(space::XXS * 2. + crate::toolbar::CONTROL_HEIGHT * 1.5), trays.size.height / 2.);
    b.click(button, NONE);
    assert!(b.canvas.read_with(b.cx, |c, _| c.popover != Some(Popover::Activity)), "its button is not there to press");
    assert_eq!(zen(&mut b), "closing", "the press fell on the backdrop");
    b.settle(CLOSE);
    assert_eq!(zen(&mut b), "closed");

    b.click(button, NONE);
    assert!(b.canvas.read_with(b.cx, |c, _| c.popover == Some(Popover::Activity)), "the bar is back");
}

#[gpui::test]
fn the_page_stands_in_for_its_card_from_the_first_frame_until_it_has_shrunk_back(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    let paged = |b: &mut Bench| b.canvas.read_with(b.cx, |c, _| c.paged_node().cloned());
    b.click(at(150., 150.), NONE);
    assert_eq!(paged(&mut b), None);
    b.cx.simulate_keystrokes("enter");
    assert_eq!(paged(&mut b), Some(a.clone()), "no card under the growing sheet");
    b.wait(20);
    assert_eq!(paged(&mut b), Some(a.clone()));
    b.settle(OPEN);
    assert_eq!(paged(&mut b), Some(a.clone()));

    b.cx.simulate_keystrokes("escape");
    assert_eq!(paged(&mut b), Some(a.clone()), "still the sheet while it shrinks");
    b.settle(CLOSE);
    assert_eq!(paged(&mut b), None, "the card is drawn again");
    b.assert_selected(&[&a]);
}

fn connected_notes(store: &Store) {
    let (a, b) = two_notes(store);
    store.connect(&a, &b, None).unwrap();
}

fn stored_edges(b: &Bench) -> Vec<(String, String, Option<String>)> {
    let g = b.other.graph().unwrap();
    let title = |id: &NodeId| g.nodes.iter().find(|n| &n.id == id).unwrap().title.clone();
    g.edges.iter().map(|e| (title(&e.from), title(&e.to), e.label.clone())).collect()
}

#[gpui::test]
fn cmd_z_brings_back_deleted_nodes_with_their_edges_and_cmd_shift_z_deletes_them_again(cx: &mut TestAppContext) {
    let mut b = open(cx, connected_notes);
    b.cx.simulate_keystrokes("secondary-a backspace");
    assert_eq!(b.titles(), Vec::<String>::new());

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(b.titles(), ["A", "B"]);
    assert_eq!(stored_edges(&b), [("A".into(), "B".into(), None)]);
    assert_eq!(b.selected().len(), 2, "what came back is selected");

    b.cx.simulate_keystrokes("secondary-shift-z");
    assert_eq!(b.titles(), Vec::<String>::new());
    b.cx.simulate_keystrokes("secondary-z secondary-z");
    assert_eq!(b.titles(), ["A", "B"], "an undo with nothing left does nothing");
}

#[gpui::test]
fn cmd_z_puts_a_dragged_node_back_where_it_was_picked_up(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.drag(at(150., 150.), at(250., 350.));
    let rect = |b: &Bench| b.other.graph().unwrap().nodes[0].rect;
    assert_eq!((rect(&b).x, rect(&b).y), (200., 300.));
    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!((rect(&b).x, rect(&b).y), (100., 100.));
}

#[gpui::test]
fn one_undo_takes_back_a_whole_editing_session_and_a_new_blank_note_leaves_no_step(cx: &mut TestAppContext) {
    let mut b = edit_note(cx, "first");
    b.cx.simulate_input("one ");
    b.wait(350);
    b.cx.simulate_input("two ");
    b.cx.simulate_keystrokes("escape");
    b.settle(CLOSE);
    assert_eq!(stored_text(&b).1, "one two first");

    b.double_click(at(600., 500.));
    b.cx.simulate_keystrokes("escape");
    b.settle(CLOSE);
    assert_eq!(b.titles(), ["Hello"]);

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(stored_text(&b).1, "first");
    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!((b.titles(), stored_text(&b).1), (vec!["Hello".to_owned()], "first".to_owned()), "nothing older to undo");
}

#[gpui::test]
fn a_click_on_a_line_picks_the_connection_and_backspace_removes_it_undoably(cx: &mut TestAppContext) {
    let mut b = open(cx, connected_notes);
    b.click(at(440., 134.), NONE);
    let picked = b.canvas.read_with(b.cx, |c, _| c.selected_edge.is_some());
    assert!(picked);
    b.assert_selected(&[]);
    b.cx.simulate_keystrokes("backspace");
    assert_eq!(stored_edges(&b), []);
    assert_eq!(b.titles(), ["A", "B"], "the nodes stay");
    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(stored_edges(&b).len(), 1);

    b.click(at(440., 400.), NONE);
    assert!(b.canvas.read_with(b.cx, |c, _| c.selected_edge.is_none()), "a click away lets go of it");
}

#[gpui::test]
fn double_clicking_a_line_labels_it_and_enter_saves_the_label(cx: &mut TestAppContext) {
    let mut b = open(cx, connected_notes);
    b.double_click(at(440., 134.));
    assert_eq!(b.titles(), ["A", "B"], "no note was made on the line");
    b.cx.simulate_input("depends on");
    b.cx.simulate_keystrokes("enter");
    assert_eq!(stored_edges(&b), [("A".into(), "B".into(), Some("depends on".into()))]);

    b.click(at(440., 134.), NONE);
    b.cx.simulate_keystrokes("enter");
    b.cx.simulate_input("nope");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(stored_edges(&b)[0].2.as_deref(), Some("depends on"));

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(stored_edges(&b)[0].2, None);
}

#[gpui::test]
fn boards_switch_with_cmd_digits_and_keep_their_own_nodes(cx: &mut TestAppContext) {
    let mut second = None;
    let mut b = open(cx, |s| {
        two_notes(s);
        second = Some(s.create_board("Trips").unwrap().id);
    });
    let second = second.unwrap();
    b.cx.simulate_keystrokes("secondary-2");
    let on = |b: &Bench| b.canvas.read_with(b.cx, |c, _| (c.board_id().clone(), c.graph.nodes.len()));
    assert_eq!(on(&b), (second.clone(), 0));

    b.double_click(at(300., 200.));
    b.cx.simulate_input("Lisbon");
    b.cx.simulate_keystrokes("escape");
    b.settle(CLOSE);
    b.other.use_board(&second).unwrap();
    assert_eq!(b.titles(), ["Lisbon"]);
    assert_eq!(Store::open(b._dir.path()).unwrap().board(), &second, "Claude would write here too");

    b.cx.simulate_keystrokes("secondary-1");
    assert_eq!(on(&b).1, 2);
    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(on(&b), (second.clone(), 1));
    assert_eq!(b.titles(), [""]);
    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(on(&b), (second, 0));
}

#[gpui::test]
fn cmd_k_finds_a_node_on_another_board_and_jumps_there(cx: &mut TestAppContext) {
    let b = open(cx, |s| {
        two_notes(s);
        let trips = s.create_board("Trips").unwrap();
        let mut s2 = Store::open(s.dir()).unwrap();
        s2.use_board(&trips.id).unwrap();
        s2.create_note("Café in Lisbon", "", Some((3000., 3000.))).unwrap();
    });
    b.cx.simulate_keystrokes("secondary-k");
    b.cx.simulate_input("cafe");
    let rows = b.canvas.read_with(b.cx, |c, _| {
        c.palette.as_ref().unwrap().rows.iter().map(|r| (r.node.title.clone(), r.elsewhere.clone())).collect::<Vec<_>>()
    });
    assert_eq!(rows, [("Café in Lisbon".to_owned(), Some("Trips".to_owned()))]);
    b.cx.simulate_keystrokes("enter");
    let (nodes, selected) = b.canvas.read_with(b.cx, |c, _| (c.graph.nodes.len(), c.selection.len()));
    assert_eq!((nodes, selected), (1, 1));
}

#[gpui::test]
fn a_new_board_from_the_menu_opens_for_renaming_and_deleting_it_asks_first(cx: &mut TestAppContext) {
    let b = open(cx, two_notes_only);
    b.canvas.update_in(b.cx, |c, window, cx| c.new_board(window, cx));
    b.cx.simulate_input("Ideas");
    b.cx.simulate_keystrokes("enter");
    let names = |b: &Bench| b.other.boards().unwrap().into_iter().map(|b| b.name).collect::<Vec<_>>();
    assert_eq!(names(&b), [brain_core::FIRST_BOARD, "Ideas"]);

    b.canvas.update_in(b.cx, |c, window, cx| c.set_board_menu(crate::boards::Menu::ConfirmDelete, window, cx));
    b.cx.simulate_keystrokes("escape");
    assert_eq!(names(&b).len(), 2, "escape cancels");
    b.canvas.update_in(b.cx, |c, window, cx| c.delete_board(window, cx));
    assert_eq!(names(&b), [brain_core::FIRST_BOARD]);
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.graph.nodes.len()), 2, "back on the board that is left");
}

/// The Board menu's boards, each with whether it is checked as the open one.
fn board_menu(b: &mut Bench) -> Vec<(String, bool)> {
    let menus = b.cx.update(|_, cx| cx.get_menus()).unwrap();
    let board = menus.into_iter().find(|m| m.name.as_ref() == "Board").unwrap();
    board
        .items
        .into_iter()
        .map_while(|item| match item {
            gpui::OwnedMenuItem::Action { name, checked, .. } => Some((name, checked)),
            _ => None,
        })
        .collect()
}

#[gpui::test]
fn the_board_menu_follows_the_boards_and_reaches_the_canvas_with_nothing_focused(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        s.create_board("Trips").unwrap();
    });
    let first = brain_core::FIRST_BOARD.to_owned();
    assert_eq!(board_menu(&mut b), [(first.clone(), true), ("Trips".to_owned(), false)]);

    b.cx.update(|window, cx| window.blur(cx));
    b.cx.run_until_parked();
    b.cx.dispatch_action(SwitchBoard(1));
    b.cx.run_until_parked();
    assert_eq!(board_menu(&mut b), [(first.clone(), false), ("Trips".to_owned(), true)]);

    b.cx.dispatch_action(NewBoard);
    b.cx.simulate_input("Ideas");
    b.cx.simulate_keystrokes("enter");
    assert_eq!(board_menu(&mut b), [(first, false), ("Trips".to_owned(), false), ("Ideas".to_owned(), true)]);
}

/// Opens "Hello" for editing, with "Rust", "GPUI" and "Rust book" beside it on the board.
fn edit_note_among_others(cx: &mut TestAppContext) -> Bench<'_> {
    let mut b = open(cx, |s| {
        s.create_note("Hello", "first", Some((100., 100.))).unwrap();
        s.create_note("Rust", "", Some((900., 900.))).unwrap();
        s.create_note("GPUI", "", Some((900., 1200.))).unwrap();
        s.create_note("Rust book", "", Some((900., 1500.))).unwrap();
    });
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("enter");
    b.settle(OPEN);
    b.cx.simulate_keystrokes("end");
    b
}

fn hello(b: &Bench) -> Node {
    b.other.graph().unwrap().nodes.into_iter().find(|n| n.title == "Hello").unwrap()
}

fn menu_labels(b: &mut Bench) -> Vec<String> {
    let canvas = b.canvas.clone();
    b.cx.update(|window, cx| canvas.read(cx).editing.as_ref().unwrap().body.read(cx).menu_labels(window, cx))
}

#[gpui::test]
fn typing_double_brackets_offers_the_board_s_titles_and_enter_links_one(cx: &mut TestAppContext) {
    let mut b = edit_note_among_others(cx);
    b.cx.simulate_input(" see [[ru");
    b.wait(50);
    assert_eq!(menu_labels(&mut b), ["Rust", "Rust book"], "the note itself is not offered");
    b.cx.simulate_keystrokes("down enter");
    b.cx.simulate_input(" now");
    b.cx.simulate_keystrokes("escape");
    let note = hello(&b);
    assert_eq!(note.body, "first see [[Rust book]] now");
    let edges = b.other.graph().unwrap().edges;
    assert_eq!(edges.iter().filter(|e| e.from == note.id && e.mention).count(), 1, "the link connects them");
}

#[gpui::test]
fn link_to_note_in_the_slash_menu_starts_a_link(cx: &mut TestAppContext) {
    let mut b = edit_note_among_others(cx);
    b.cx.simulate_keystrokes("enter");
    b.cx.simulate_input("/link");
    b.cx.simulate_keystrokes("enter");
    b.wait(50);
    assert_eq!(menu_labels(&mut b), ["Rust", "GPUI", "Rust book"]);
    b.cx.simulate_input("gp");
    b.cx.simulate_keystrokes("enter escape");
    assert_eq!(hello(&b).body, "first\n\n[[GPUI]]");
}

#[gpui::test]
fn escape_shuts_the_link_menu_and_leaves_the_brackets_as_typed(cx: &mut TestAppContext) {
    let mut b = edit_note_among_others(cx);
    b.cx.simulate_input(" [[ru");
    b.cx.simulate_keystrokes("escape");
    assert!(menu_labels(&mut b).is_empty());
    b.cx.simulate_input("st]]");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(hello(&b).body, "first [[rust]]", "typed by hand, still a link");
    assert_eq!(b.other.graph().unwrap().edges.len(), 1);
}

fn body_tokens(b: &mut Bench) -> Vec<(String, String)> {
    b.canvas.read_with(b.cx, |c, cx| c.editing.as_ref().unwrap().body.read(cx).link_tokens(cx))
}

#[gpui::test]
fn a_typed_link_becomes_one_piece_showing_its_title_while_the_text_keeps_the_brackets(cx: &mut TestAppContext) {
    let mut b = edit_note_among_others(cx);
    b.cx.simulate_input(" see [[Rust|the language]] and [[GP");
    assert_eq!(body_tokens(&mut b), [("rust".to_owned(), "the language".to_owned())], "the open one stays text");
    b.cx.simulate_input("UI]]");
    assert_eq!(body_tokens(&mut b).len(), 2);
    b.cx.simulate_keystrokes("backspace");
    assert_eq!(body_tokens(&mut b).len(), 1, "backspace takes the whole link");
    b.cx.simulate_keystrokes("escape");
    assert_eq!(hello(&b).body, "first see [[Rust|the language]] and ");
}

#[gpui::test]
fn opening_a_link_leaves_the_note_for_the_one_it_names(cx: &mut TestAppContext) {
    let mut b = edit_note_among_others(cx);
    b.cx.simulate_input(" [[GPUI]]");
    let gpui_rect = b.other.graph().unwrap().nodes.into_iter().find(|n| n.title == "GPUI").unwrap().rect;
    let start = b.canvas.read_with(b.cx, |c, _| c.camera);
    b.canvas.update_in(b.cx, |c, window, cx| c.open_link("gpui", None, window, cx));
    b.wait(crate::trip::FLY_AT.as_millis() as u64 + 240);
    let (editing, flying) = b.canvas.read_with(b.cx, |c, _| (c.editing.is_some(), c.trip.is_some()));
    assert_eq!((editing, flying), (false, true), "the page went home and the camera is on its way");
    b.cx.run_until_parked();
    b.wait(crate::trip::ARRIVE_AT.as_millis() as u64);
    b.settle(OPEN);
    let (open, camera, viewport) = b.cx.update(|window, cx| {
        let c = b.canvas.read(cx);
        (c.editing.as_ref().map(|e| e.id.clone()), c.camera, window.viewport_size())
    });
    assert_ne!(camera, start);
    let (x, y) = gpui_rect.center();
    assert_eq!(camera.to_screen(World { x, y }), at(f32::from(viewport.width) / 2., f32::from(viewport.height) / 2.), "landed on it");
    let gpui = b.other.graph().unwrap().nodes.into_iter().find(|n| n.title == "GPUI").unwrap().id;
    assert_eq!(open, Some(gpui));
    assert_eq!(hello(&b).body, "first [[GPUI]]", "the note it left was saved");
}

fn ghost_from_link() -> Option<crate::trip::Ghost> {
    Some(crate::trip::Ghost { label: "GPUI".into(), from: Bounds::new(at(700., 180.), size(px(40.), px(22.))) })
}

fn title_hidden(b: &mut Bench) -> Option<bool> {
    b.canvas.read_with(b.cx, |c, cx| c.editing.as_ref().map(|e| e.body.read(cx).title_hidden()))
}

#[gpui::test]
fn the_link_s_text_stands_in_for_the_linked_title_until_it_lands(cx: &mut TestAppContext) {
    let mut b = edit_note_among_others(cx);
    b.canvas.update_in(b.cx, |c, window, cx| c.open_link("gpui", ghost_from_link(), window, cx));
    b.wait(crate::trip::ARRIVE_AT.as_millis() as u64 + 100);
    assert_eq!(title_hidden(&mut b), Some(true), "the page's title waits for the text");
    b.wait((crate::trip::END - crate::trip::ARRIVE_AT).as_millis() as u64);
    assert_eq!(title_hidden(&mut b), Some(false), "and shows once it has landed");
    assert!(b.canvas.read_with(b.cx, |c, _| c.trip.is_none()));
}

#[gpui::test]
fn escape_during_the_arrival_leaves_no_title_hidden(cx: &mut TestAppContext) {
    let mut b = edit_note_among_others(cx);
    b.canvas.update_in(b.cx, |c, window, cx| c.open_link("gpui", ghost_from_link(), window, cx));
    b.wait(crate::trip::ARRIVE_AT.as_millis() as u64 + 100);
    b.canvas.update_in(b.cx, |c, window, cx| c.escape(&Escape, window, cx));
    assert_eq!(title_hidden(&mut b), Some(false));
}

#[gpui::test]
fn a_page_reached_through_a_link_opens_without_flashing_a_selection_ring(cx: &mut TestAppContext) {
    let mut b = edit_note_among_others(cx);
    b.canvas.update_in(b.cx, |c, window, cx| c.open_link("gpui", ghost_from_link(), window, cx));
    let mut rings = Vec::new();
    for _ in 0..70 {
        rings.push(b.cx.update(|_, cx| {
            let c = b.canvas.read(cx);
            let look = c.zen.look(cx.background_executor().now());
            c.editing.as_ref().filter(|_| !c.zen.is_closed()).map(|e| (c.node(&e.id).unwrap().title.clone(), c.page_ring(&e.id, look.ring)))
        }));
        b.wait(16);
    }
    let on_gpui: Vec<f32> = rings.iter().flatten().filter(|(t, _)| t == "GPUI").map(|(_, r)| *r).collect();
    assert!(!on_gpui.is_empty(), "the GPUI page opened");
    assert!(on_gpui.iter().all(|r| *r == 0.0), "rings on the arriving page: {on_gpui:?}");
}

#[gpui::test]
fn the_link_s_text_lands_exactly_where_the_page_draws_its_title(cx: &mut TestAppContext) {
    let mut b = edit_note_among_others(cx);
    b.canvas.update_in(b.cx, |c, window, cx| c.open_link("gpui", ghost_from_link(), window, cx));
    b.wait(crate::trip::END.as_millis() as u64 - 20);
    b.cx.update(|window, _| window.refresh());
    b.cx.run_until_parked();
    let canvas = b.canvas.clone();
    let (spot, row) = b.cx.update(|window, cx| {
        let c = canvas.read(cx);
        let now = cx.background_executor().now();
        let t = c.trip.as_ref().expect("still on the trip");
        let spot = t.ghost(now, c.title_spot(&t.to, now, window.viewport_size()).unwrap()).unwrap().1;
        (spot, c.editing.as_ref().unwrap().body.read(cx).title_bounds())
    });
    let inset = crate::block_editor::GUTTER + crate::block_editor::TITLE_INSET;
    assert_eq!(spot.origin, row.origin + at(inset, 0.), "the input's text starts {inset} into its row");
    // 20ms before the end the text is a hair short of the page title's type,
    // which is larger than the card's.
    let close = |a: f32, b: f32| (a - b).abs() < 0.01;
    assert!(close(spot.size, crate::block_editor::PAGE_TITLE.0.size), "size {}", spot.size);
    assert!(close(spot.line, f32::from(row.size.height)), "line {}", spot.line);
}

fn spotlit(b: &mut Bench) -> Option<Vec<String>> {
    b.canvas.read_with(b.cx, |c, _| {
        let title = |id: &NodeId| c.node(id).unwrap().title.clone();
        c.spotlight().map(|s| s.iter().map(title).collect())
    })
}

fn strengths(b: &mut Bench) -> Vec<Strength> {
    b.canvas.read_with(b.cx, |c, _| c.curves().into_iter().map(|w| w.strength).collect())
}

/// A and B connected at the top, C alone below them.
fn pair_and_stranger(store: &Store) -> NodeId {
    let (a, b) = two_notes(store);
    store.connect(&a, &b, None).unwrap();
    store.create_note("C", "", Some((100., 400.))).unwrap();
    a
}

#[gpui::test]
fn selecting_a_node_dims_everything_not_connected_to_it(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        pair_and_stranger(s);
    });
    assert_eq!(spotlit(&mut b), None);

    b.click(at(150., 150.), NONE);
    let mut lit = spotlit(&mut b).unwrap();
    lit.sort();
    assert_eq!(lit, ["A", "B"]);

    b.click(at(900., 700.), NONE);
    assert_eq!(spotlit(&mut b), None);

    b.click(at(150., 450.), NONE);
    assert_eq!(spotlit(&mut b), Some(vec!["C".into()]));
    b.cx.simulate_keystrokes("escape");
    assert_eq!(spotlit(&mut b), None);
}

#[gpui::test]
fn selecting_two_nodes_lights_both_neighborhoods(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        let (a, bb) = two_notes(s);
        let c = s.create_note("C", "", Some((100., 400.))).unwrap().id;
        let d = s.create_note("D", "", Some((500., 400.))).unwrap().id;
        s.create_note("E", "", Some((900., 400.))).unwrap();
        s.connect(&a, &bb, None).unwrap();
        s.connect(&c, &d, None).unwrap();
    });
    b.click(at(150., 150.), NONE);
    b.click(at(150., 450.), SHIFT);
    let mut lit = spotlit(&mut b).unwrap();
    lit.sort();
    assert_eq!(lit, ["A", "B", "C", "D"]);
}

#[gpui::test]
fn selecting_a_group_lights_the_nodes_it_frames(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        let (a, bb, _) = framed_pair(s);
        let far = s.create_note("Far", "", Some((100., 700.))).unwrap().id;
        s.connect(&a, &bb, None).unwrap();
        s.connect(&bb, &far, None).unwrap();
    });
    b.click(at(150., 260.), NONE);
    let mut lit = spotlit(&mut b).unwrap();
    lit.sort();
    assert_eq!(lit, ["A", "B", "Far", "Pair"]);
    assert_eq!(strengths(&mut b), [Strength::Plain, Strength::Plain]);
}

#[gpui::test]
fn an_edge_stays_lit_only_when_it_touches_the_selection(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        let (a, bb) = two_notes(s);
        let d = s.create_note("D", "", Some((900., 100.))).unwrap().id;
        s.connect(&a, &bb, None).unwrap();
        s.connect(&bb, &d, None).unwrap();
    });
    assert_eq!(strengths(&mut b), [Strength::Plain, Strength::Plain]);

    b.click(at(150., 150.), NONE);
    assert_eq!(strengths(&mut b), [Strength::Lit, Strength::Dimmed]);
}

fn thinking_with(b: &mut Bench, thinker: impl Fn(&think::Ask) -> Result<Vec<Thought>> + Send + Sync + 'static) {
    b.canvas.update(b.cx, |c, _| c.thinker = Arc::new(thinker));
}

fn thoughts(titles: &[&str]) -> Vec<Thought> {
    titles.iter().map(|t| Thought { title: (*t).into(), body: format!("{t} body") }).collect()
}

fn ask_about_everything(b: &mut Bench, question: &str) {
    b.cx.simulate_keystrokes("secondary-a secondary-j");
    b.cx.simulate_input(question);
    b.cx.simulate_keystrokes("enter");
}

fn is_idle(b: &mut Bench) -> bool {
    b.canvas.read_with(b.cx, |c, _| matches!(c.thinking, Thinking::Idle))
}

#[gpui::test]
fn thinking_about_two_notes_adds_linked_selected_notes_as_one_undo_step(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, bb) = ids.unwrap();
    thinking_with(&mut b, |ask| {
        assert_eq!(ask.question, Question::Free("What are the weak points?".into()));
        let titles: Vec<_> = ask.sources.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["A", "B"]);
        Ok(thoughts(&["Objection", "Gap"]))
    });
    ask_about_everything(&mut b, "What are the weak points?");
    b.wait(50);

    let graph = b.other.graph().unwrap();
    assert_eq!(b.titles(), ["A", "B", "Objection", "Gap"]);
    let new: Vec<&Node> = graph.nodes.iter().filter(|n| n.title == "Objection" || n.title == "Gap").collect();
    assert_eq!(new[0].body, "Objection body");
    for n in &new {
        for source in [&a, &bb] {
            assert!(graph.edges.iter().any(|e| &e.from == source && e.to == n.id), "{} is linked from {source:?}", n.title);
        }
    }
    assert_eq!(graph.edges.len(), 4);
    for n in &new {
        let overlapping = graph.nodes.iter().filter(|o| o.id != n.id && crate::interaction::intersects(o.rect, n.rect)).count();
        assert_eq!(overlapping, 0, "{} overlaps a node", n.title);
    }
    let mut selected = b.selected();
    selected.sort();
    let mut expected: Vec<NodeId> = new.iter().map(|n| n.id.clone()).collect();
    expected.sort();
    assert_eq!(selected, expected);
    assert!(is_idle(&mut b));

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(b.titles(), ["A", "B"]);
    assert_eq!(b.other.graph().unwrap().edges.len(), 0);
}

#[gpui::test]
fn a_new_note_starts_past_the_edge_label(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    thinking_with(&mut b, |_| Ok(thoughts(&["Objection"])));
    ask_about_everything(&mut b, "Why did the team choose this approach over every alternative?");
    b.wait(50);

    let graph = b.other.graph().unwrap();
    let source = graph.nodes.iter().find(|n| n.title == "B").unwrap().rect;
    let note = graph.nodes.iter().find(|n| n.title == "Objection").unwrap().rect;
    let label = graph.edges.iter().find_map(|e| e.label.clone()).unwrap();
    assert_eq!(label, "Why did the team choose this…");
    assert!(note.x - (source.x + source.w) >= 150., "gap was {}", note.x - (source.x + source.w));
}

#[gpui::test]
fn thoughts_that_land_off_screen_are_brought_into_view(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    thinking_with(&mut b, |_| Ok(thoughts(&["Objection", "Gap"])));
    b.canvas.update(b.cx, |c, _| c.camera = Camera { offset: point(px(1500.), px(-60.)), zoom: 1.0 });
    ask_about_everything(&mut b, "What is missing?");
    b.wait(50);
    let mid = b.canvas.read_with(b.cx, |c, _| c.camera);
    assert_ne!(mid, Camera { offset: point(px(1500.), px(-60.)), zoom: 1.0 }, "it has started moving");
    b.wait(400);

    let (camera, rects): (Camera, Vec<Rect>) =
        b.canvas.read_with(b.cx, |c, _| (c.camera, c.graph.nodes.iter().map(|n| n.rect).collect()));
    assert_eq!(rects.len(), 4);
    assert_eq!(camera.zoom, 1.0, "it fits at the current zoom");
    for r in rects {
        let on = camera.rect_to_screen(r);
        assert!(on.left() >= px(0.) && on.right() <= px(1920.), "{on:?}");
        assert!(on.top() >= px(top_bar::HEIGHT) && on.bottom() <= px(1080. - bottom_bar::HEIGHT), "{on:?}");
    }
}

#[gpui::test]
fn a_scroll_during_the_reveal_cancels_it_and_keeps_the_users_camera(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    thinking_with(&mut b, |_| Ok(thoughts(&["Objection"])));
    let start = Camera { offset: point(px(1500.), px(-60.)), zoom: 1.0 };
    b.canvas.update(b.cx, |c, _| c.camera = start);
    ask_about_everything(&mut b, "What is missing?");
    b.wait(100);
    b.cx.simulate_event(ScrollEvent {
        position: at(300., 600.),
        delta: gpui::ScrollDelta::Pixels(at(0., 40.)),
        ..Default::default()
    });
    let theirs = b.canvas.read_with(b.cx, |c, _| c.camera);
    assert_ne!(theirs, start);
    b.wait(400);
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.camera), theirs);
    assert!(b.canvas.read_with(b.cx, |c, _| c.glide.is_none()));
}

#[gpui::test]
fn thoughts_that_land_in_view_leave_the_camera_alone(cx: &mut TestAppContext) {
    // Well clear of the bars, so the thought lands in view too.
    let mut b = open(cx, |s| {
        s.create_note("A", "", Some((200., 200.))).unwrap();
        s.create_note("B", "", Some((600., 200.))).unwrap();
    });
    thinking_with(&mut b, |_| Ok(thoughts(&["Objection"])));
    ask_about_everything(&mut b, "What is missing?");
    b.wait(50);
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.camera), Camera::default());
    assert_eq!(b.titles().len(), 3);
}

#[gpui::test]
fn long_thoughts_are_placed_clear_of_each_other_once_fitted(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    let paragraph = "word ".repeat(40);
    let body = format!("{paragraph}\n\n{paragraph}\n\n{paragraph}\n\n- [ ] one\n- [ ] two\n- [ ] three");
    thinking_with(&mut b, move |_| {
        Ok(["First", "Second", "Third"]
            .map(|t| Thought { title: t.into(), body: body.clone() })
            .to_vec())
    });
    ask_about_everything(&mut b, "What is missing?");
    b.wait(50);

    let rects: Vec<(String, Rect)> =
        b.canvas.read_with(b.cx, |c, _| c.graph.nodes.iter().map(|n| (n.title.clone(), n.rect)).collect());
    assert_eq!(rects.len(), 5);
    assert!(rects.iter().any(|(t, r)| t == "First" && r.h > NOTE_SIZE.1), "the thoughts were fitted to their text");
    for (i, (a, ra)) in rects.iter().enumerate() {
        for (b, rb) in &rects[i + 1..] {
            assert!(!crate::interaction::intersects(*ra, *rb), "{a} overlaps {b}");
        }
    }
}

#[gpui::test]
fn a_failed_request_shows_its_error_and_creates_nothing(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    thinking_with(&mut b, |_| Err(anyhow::anyhow!("Claude Code is not installed\nsecond line")));
    ask_about_everything(&mut b, "What is missing?");
    b.wait(50);
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(&c.thinking, Thinking::Failed(m) if m == "Claude Code is not installed")));
    assert_eq!(b.titles(), ["A", "B"]);

    b.wait(6_000);
    assert!(is_idle(&mut b), "the message goes away by itself");
}

#[gpui::test]
fn cmd_j_with_nothing_selected_does_nothing(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    b.cx.simulate_keystrokes("secondary-j");
    assert!(is_idle(&mut b));
}

/// Where the Ask Claude button sits: the dock's right end.
fn ask_claude_button(b: &mut Bench) -> Point<Pixels> {
    b.cx.debug_bounds("ask-claude-button").expect("the Ask Claude button is drawn").center()
}

#[gpui::test]
fn clicking_ask_claude_with_a_note_selected_opens_the_ask_field_and_keeps_the_selection(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    b.click(at(150., 150.), NONE);
    b.assert_selected(&[&a]);

    let button = ask_claude_button(&mut b);
    b.click(button, NONE);
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(c.thinking, Thinking::Choosing(_))));
    b.assert_selected(&[&a]);
}

#[gpui::test]
fn with_nothing_selected_the_ask_claude_button_does_nothing(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    assert!(!b.canvas.read_with(b.cx, |c, _| c.ask_ready()));
    let button = ask_claude_button(&mut b);
    b.click(button, NONE);
    assert!(is_idle(&mut b), "there is nothing to ask about");
}

#[gpui::test]
fn selecting_a_note_lights_the_button_and_it_opens_the_menu(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    b.click(at(150., 150.), NONE);
    assert!(b.canvas.read_with(b.cx, |c, _| c.ask_ready()));
    b.wait(300);
    let button = ask_claude_button(&mut b);
    b.click(button, NONE);
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(c.thinking, Thinking::Choosing(_))));
}

#[gpui::test]
fn the_dock_moves_nothing_as_the_selection_comes_and_goes(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    let dock = |b: &mut Bench| ["tool-shape", "ask-claude-button"].map(|it| b.cx.debug_bounds(it).unwrap_or_else(|| panic!("{it} is drawn")));
    let rest = dock(&mut b);
    b.click(at(150., 150.), NONE);
    assert_eq!(dock(&mut b), rest, "one selected");
    b.cx.simulate_keystrokes("secondary-a");
    assert!(b.cx.debug_bounds("arrange-button").is_some(), "Arrange stands beside the dock");
    assert_eq!(dock(&mut b), rest, "two selected");
}

#[gpui::test]
fn in_the_narrowest_window_the_bars_fit_side_by_side(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.cx.simulate_resize(gpui::size(px(750.), px(480.)));
    b.cx.simulate_keystrokes("secondary-a");
    b.wait(50);
    let mut on = |it: &'static str| b.cx.debug_bounds(it).unwrap_or_else(|| panic!("{it} is drawn"));
    let (ask, arrange, views) = (on("ask-claude-button"), on("arrange-button"), on("views-button"));
    assert!(ask.right() + px(space::XS) <= views.left(), "{ask:?} is clear of {views:?}");
    assert!(!arrange.intersects(&ask) && !arrange.intersects(&views), "{arrange:?} is clear of both");
    let settings = on("settings-button");
    assert!(settings.right() <= px(750.), "{settings:?} is inside the window");
}

#[gpui::test]
fn the_shape_list_opens_over_the_dock_and_picks_a_form(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let caret = b.cx.debug_bounds("tool-forms").expect("the caret is drawn").center();
    b.click(caret, NONE);
    b.wait(300);
    let form = b.cx.debug_bounds("tool-diamond").expect("the forms are listed");
    assert!(form.bottom() <= caret.y, "{form:?} is over the dock");
    b.click(form.center(), NONE);
    assert!(b.canvas.read_with(b.cx, |c, _| c.tool == crate::tools::Tool::Shape(brain_core::Form::Diamond) && c.popover.is_none()));
}

#[gpui::test]
fn the_button_stays_lit_while_a_request_runs_with_nothing_selected(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    let board = b.canvas.read_with(b.cx, |c, _| c.board_id().clone());
    b.click(at(150., 150.), NONE);
    b.canvas.update(b.cx, |c, cx| {
        c.thinking = Thinking::Running { board, anchor: Rect { x: 0., y: 0., w: 10., h: 10. }, sources: vec![a], from: Vec::new(), label: String::new() };
        c.selection.clear();
        cx.notify();
    });
    b.wait(300);
    assert!(b.canvas.read_with(b.cx, |c, _| c.ask_ready()));
    let button = ask_claude_button(&mut b);
    b.click(button, NONE);
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(c.thinking, Thinking::Running { .. })), "inert while running");
}

#[gpui::test]
fn only_the_cards_claude_is_reading_pulse_and_only_while_it_runs(cx: &mut TestAppContext) {
    let mut ids = None;
    let b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, bb) = ids.unwrap();
    let board = b.canvas.read_with(b.cx, |c, _| c.board_id().clone());
    let mut thinking = Thinking::Idle;
    assert!(!thinking.reads(&a));
    thinking = Thinking::Running { board, anchor: Rect { x: 0., y: 0., w: 10., h: 10. }, sources: vec![a.clone()], from: Vec::new(), label: String::new() };
    assert!(thinking.reads(&a));
    assert!(!thinking.reads(&bb));
    assert!(!Thinking::Failed("x".into()).reads(&a));
}

#[gpui::test]
fn a_failure_keeps_the_button_lit_after_the_selection_is_cleared(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    thinking_with(&mut b, |_| Err(anyhow::anyhow!("nope")));
    ask_about_everything(&mut b, "What is missing?");
    b.wait(50);
    b.click(at(1500., 700.), NONE);
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(c.thinking, Thinking::Failed(_)) && c.ask_ready()));
    b.wait(6_000);
    assert!(!b.canvas.read_with(b.cx, |c, _| c.ask_ready()));
}

#[gpui::test]
fn escape_closes_the_ask_field_and_keeps_the_selection(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("secondary-j");
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(c.thinking, Thinking::Choosing(_))));

    b.cx.simulate_keystrokes("escape");
    assert!(is_idle(&mut b));
    b.assert_selected(&[&a]);
}

#[gpui::test]
fn cmd_j_while_a_request_runs_does_nothing(cx: &mut TestAppContext) {
    let mut ids = None;
    let b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    let board = b.canvas.read_with(b.cx, |c, _| c.board_id().clone());
    b.canvas.update(b.cx, |c, _| {
        c.thinking = Thinking::Running {
            board,
            anchor: Rect { x: 0., y: 0., w: 10., h: 10. },
            sources: vec![a],
            from: Vec::new(),
            label: String::new(),
        };
    });
    b.cx.simulate_keystrokes("secondary-a secondary-j");
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(c.thinking, Thinking::Running { .. })));
}

#[gpui::test]
fn a_thought_that_arrives_after_a_board_switch_lands_on_its_own_board(cx: &mut TestAppContext) {
    let mut ids = None;
    let b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, bb) = ids.unwrap();
    let first = b.canvas.read_with(b.cx, |c, _| c.board_id().clone());
    let second = b.other.create_board("Other").unwrap().id;
    b.canvas.update_in(b.cx, |c, window, cx| {
        c.thinking = Thinking::Running {
            board: first.clone(),
            anchor: Rect { x: 76., y: 44., w: 728., h: 148. },
            sources: vec![a.clone(), bb.clone()],
            from: vec![a, bb],
            label: "Why?".into(),
        };
        c.switch_board(&second, window, cx);
        c.thought(Ok(thoughts(&["Late"])), window, cx);
    });

    assert_eq!(b.other.graph_of(&second).unwrap().nodes.len(), 0);
    let home = b.other.graph_of(&first).unwrap();
    assert_eq!(home.nodes.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["A", "B", "Late"]);
    assert_eq!(home.edges.len(), 2);
    assert!(b.canvas.read_with(b.cx, |c, _| c.selection.is_empty()));
}

type Asked = Arc<std::sync::Mutex<Vec<(String, Vec<String>)>>>;

fn asked_questions(b: &mut Bench) -> Asked {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    thinking_with(b, move |ask| {
        let context = ask.context.iter().map(|c| c.title.clone()).collect();
        let question = match &ask.question {
            Question::Summary => "<summary>".to_owned(),
            Question::Free(text) => text.clone(),
        };
        log.lock().unwrap().push((question, context));
        Ok(thoughts(&["Answer"]))
    });
    seen
}

#[gpui::test]
fn a_typed_question_is_asked_and_its_answer_is_labelled_with_it(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    let seen = asked_questions(&mut b);
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("secondary-j");
    b.cx.simulate_input("What is missing?");
    b.cx.simulate_keystrokes("enter");
    b.wait(50);

    assert_eq!(seen.lock().unwrap()[0].0, "What is missing?");
    let graph = b.other.graph().unwrap();
    let answer = graph.nodes.iter().find(|n| n.title == "Answer").expect("the answer note exists");
    let edge = graph.edges.iter().find(|e| e.from == a && e.to == answer.id).expect("edge from A");
    assert_eq!(edge.label.as_deref(), Some("What is missing?"));
}

#[gpui::test]
fn ask_claude_notes_are_claudes_and_survive_undo_while_the_users_stay_the_users(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    thinking_with(&mut b, |_| Ok(thoughts(&["Answer"])));
    ask_about_everything(&mut b, "What is missing?");
    b.wait(50);
    let origins = |b: &Bench| -> Vec<(String, brain_core::Origin)> {
        b.other.graph().unwrap().nodes.iter().map(|n| (n.title.clone(), n.origin)).collect()
    };
    use brain_core::Origin::{Claude, User};
    assert_eq!(origins(&b), [("A".into(), User), ("B".into(), User), ("Answer".into(), Claude)]);

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(b.titles(), ["A", "B"]);
    b.cx.simulate_keystrokes("secondary-shift-z");
    assert_eq!(origins(&b), [("A".into(), User), ("B".into(), User), ("Answer".into(), Claude)]);
}

#[gpui::test]
fn a_long_question_labels_every_edge_with_its_shortened_form(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    asked_questions(&mut b);
    ask_about_everything(&mut b, "Why did the team choose this approach over every alternative?");
    b.wait(50);
    let graph = b.other.graph().unwrap();
    assert_eq!(graph.edges.len(), 2);
    assert!(graph.edges.iter().all(|e| e.label.as_deref() == Some("Why did the team choose this…")));
}

#[gpui::test]
fn enter_in_an_empty_question_field_summarizes_the_selected_notes(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, bb) = ids.unwrap();
    let seen = asked_questions(&mut b);
    b.cx.simulate_keystrokes("secondary-a secondary-j");
    b.cx.simulate_input("   ");
    b.cx.simulate_keystrokes("enter");
    b.wait(50);
    assert_eq!(seen.lock().unwrap()[0].0, "<summary>");
    let graph = b.other.graph().unwrap();
    let note = graph.nodes.iter().find(|n| n.title == "Answer").expect("the summary note exists");
    let mut edges: Vec<_> = graph.edges.iter().map(|e| (e.from.clone(), e.to.clone(), e.label.clone())).collect();
    edges.sort_by(|x, y| x.0.cmp(&y.0));
    let mut expected = vec![(a, note.id.clone(), Some("Summary".to_owned())), (bb, note.id.clone(), Some("Summary".to_owned()))];
    expected.sort_by(|x, y| x.0.cmp(&y.0));
    assert_eq!(edges, expected);
}

/// Seeds `framed_pair` and selects its group by the header.
fn select_framed_group(cx: &mut TestAppContext) -> (Bench<'_>, NodeId) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(framed_pair(s)));
    let (_, _, frame) = ids.unwrap();
    b.click(at(400., 260.), NONE);
    b.assert_selected(&[&frame]);
    (b, frame)
}

#[gpui::test]
fn enter_in_an_empty_field_summarizes_a_selected_group_from_the_group(cx: &mut TestAppContext) {
    let (mut b, frame) = select_framed_group(cx);
    let prompts = Arc::new(std::sync::Mutex::new(Vec::new()));
    let record = prompts.clone();
    thinking_with(&mut b, move |ask| {
        let titles: Vec<String> = ask.sources.iter().map(|s| s.title.clone()).collect();
        record.lock().unwrap().push((ask.question.clone(), titles, think::prompt(ask)));
        Ok(thoughts(&["Synthesis"]))
    });
    b.cx.simulate_keystrokes("secondary-j enter");
    b.wait(50);

    let prompts = prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1);
    assert_eq!(prompts[0].0, Question::Summary);
    assert_eq!(prompts[0].1, ["A", "B"]);
    assert!(prompts[0].2.contains("These notes are inside the group \"Pair\"."),"{}", prompts[0].2);

    let graph = b.other.graph().unwrap();
    let group = graph.nodes.iter().find(|n| n.id == frame).unwrap().rect;
    let note = graph.nodes.iter().find(|n| n.title == "Synthesis").expect("one new note");
    assert_eq!(graph.nodes.len(), 4);
    assert!(!crate::interaction::intersects(note.rect, group), "{:?} sits inside {group:?}", note.rect);
    assert_eq!(graph.edges.len(), 1);
    assert_eq!((&graph.edges[0].from, &graph.edges[0].to), (&frame, &note.id));
    assert_eq!(graph.edges[0].label.as_deref(), Some("Summary"));

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(b.titles(), ["A", "B", "Pair"]);
    assert_eq!(b.other.graph().unwrap().edges.len(), 0);
}

#[gpui::test]
fn a_free_question_on_a_group_links_from_the_group_with_the_question(cx: &mut TestAppContext) {
    let (mut b, frame) = select_framed_group(cx);
    let seen = asked_questions(&mut b);
    b.cx.simulate_keystrokes("secondary-j");
    b.cx.simulate_input("What is missing?");
    b.cx.simulate_keystrokes("enter");
    b.wait(50);
    assert_eq!(seen.lock().unwrap()[0].0, "What is missing?");
    let graph = b.other.graph().unwrap();
    assert_eq!(graph.edges.len(), 1);
    assert_eq!(graph.edges[0].from, frame);
    assert_eq!(graph.edges[0].label.as_deref(), Some("What is missing?"));
}

#[gpui::test]
fn summarizing_an_empty_group_says_so_and_asks_nothing(cx: &mut TestAppContext) {
    let mut id = None;
    let mut b = open(cx, |s| {
        id = Some(s.create_group("Empty", Rect { x: 76., y: 244., w: 400., h: 200. }).unwrap().id);
    });
    let seen = asked_questions(&mut b);
    b.click(at(300., 260.), NONE);
    b.assert_selected(&[&id.unwrap()]);
    b.cx.simulate_keystrokes("secondary-j enter");
    b.wait(50);
    assert!(seen.lock().unwrap().is_empty());
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(&c.thinking, Thinking::Failed(m) if m == "This group is empty")));
    assert_eq!(b.titles(), ["Empty"]);
}

#[gpui::test]
fn digits_are_typed_into_the_field_and_ask_nothing(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    let seen = asked_questions(&mut b);
    b.cx.simulate_keystrokes("secondary-a secondary-j 2");
    b.wait(50);
    assert!(seen.lock().unwrap().is_empty());
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(c.thinking, Thinking::Choosing(_))));
    b.cx.simulate_keystrokes("enter");
    b.wait(50);
    assert_eq!(seen.lock().unwrap()[0].0, "2");
}

#[gpui::test]
fn typing_in_the_question_field_does_not_delete_the_selection(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("secondary-j");
    b.cx.simulate_input("ab");
    b.cx.simulate_keystrokes("backspace backspace backspace");
    assert_eq!(b.titles(), ["A", "B"]);
    assert_eq!(b.selected().len(), 1);
}

#[gpui::test]
fn closing_the_question_menu_returns_the_keyboard_to_the_canvas(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("secondary-j escape");
    b.assert_selected(&[&a]);
    b.cx.simulate_keystrokes("backspace");
    assert_eq!(b.titles(), ["B"], "the canvas has the keyboard again");
}

#[gpui::test]
fn asking_about_an_answer_sends_the_notes_linked_to_it_as_context(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| {
        let (a, bb) = two_notes(s);
        s.connect(&a, &bb, None).unwrap();
        ids = Some((a, bb));
    });
    let seen = asked_questions(&mut b);
    b.click(at(550., 150.), NONE);
    b.cx.simulate_keystrokes("secondary-j");
    b.cx.simulate_input("Why?");
    b.cx.simulate_keystrokes("enter");
    b.wait(50);
    let (question, context) = seen.lock().unwrap()[0].clone();
    assert_eq!(question, "Why?");
    assert_eq!(context, ["A"]);
    assert!(ids.is_some());
}

/// Five loose notes and one already framed by the group "Fixed", far to the right.
fn loose_and_framed(store: &Store) -> (Vec<NodeId>, NodeId, NodeId) {
    let at = [(100., 100.), (500., 100.), (900., 100.), (100., 400.), (500., 400.)];
    let loose = ["N1", "N2", "N3", "N4", "N5"]
        .iter()
        .zip(at)
        .map(|(title, at)| store.create_note(title, "", Some(at)).unwrap().id)
        .collect();
    let framed = store.create_note("Kept", "", Some((3000., 100.))).unwrap().id;
    let frame = store.create_group("Fixed", Rect { x: 2976., y: 44., w: 328., h: 260. }).unwrap().id;
    (loose, framed, frame)
}

type Requests = Arc<std::sync::Mutex<Vec<Vec<String>>>>;

/// Fakes Claude: each topic is a title and the titles of its notes, answered in
/// the indexes the request gave them; records the titles it was asked about.
fn organizing_with(b: &mut Bench, topics: &'static [(&'static str, &'static [&'static str])]) -> Requests {
    let seen: Requests = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    b.canvas.update(b.cx, |c, _| {
        c.organizer = Arc::new(move |request| {
            let titles: Vec<String> = request.notes.iter().map(|n| n.title.clone()).collect();
            log.lock().unwrap().push(titles.clone());
            Ok(topics
                .iter()
                .map(|(title, notes)| think::Topic {
                    title: (*title).into(),
                    notes: notes.iter().map(|n| titles.iter().position(|t| t == n).unwrap_or(99)).collect(),
                })
                .collect())
        });
    });
    seen
}

fn stored_rects(b: &Bench) -> Vec<(String, Rect)> {
    b.other.graph().unwrap().nodes.iter().map(|n| (n.title.clone(), n.rect)).collect()
}

#[gpui::test]
fn organizing_groups_the_loose_notes_by_topic_in_one_undo_step(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(loose_and_framed(s)));
    let (loose, kept, fixed) = ids.unwrap();
    let seen = organizing_with(&mut b, &[("Money", &["N1", "N3", "N5"]), ("People", &["N2", "N4"])]);
    let before = stored_rects(&b);

    b.cx.simulate_keystrokes("secondary-shift-j");
    b.wait(50);

    assert_eq!(*seen.lock().unwrap(), [["N1", "N2", "N3", "N4", "N5"]], "the framed note is not asked about");
    let graph = b.other.graph().unwrap();
    let group = |title: &str| graph.nodes.iter().find(|n| n.title == title && n.kind == NodeKind::Group).unwrap();
    let framed_by = |g: &Node| -> Vec<String> {
        let mut titles: Vec<String> = graph.nodes.iter().filter(|n| g.frames(n)).map(|n| n.title.clone()).collect();
        titles.sort();
        titles
    };
    assert_eq!(framed_by(group("Money")), ["N1", "N3", "N5"]);
    assert_eq!(framed_by(group("People")), ["N2", "N4"]);
    assert_eq!(framed_by(group("Fixed")), ["Kept"]);
    assert_eq!(group("Money").origin, Origin::Claude);
    assert_eq!(group("People").origin, Origin::Claude);
    assert_eq!(graph.nodes.len(), 9);
    let kept_node = graph.nodes.iter().find(|n| n.id == kept).unwrap();
    assert_eq!(kept_node.rect, before.iter().find(|(t, _)| t == "Kept").unwrap().1, "the framed note stayed");
    for (i, a) in graph.nodes.iter().enumerate() {
        for o in &graph.nodes[i + 1..] {
            let nested = a.frames(o) || o.frames(a);
            assert!(nested || !crate::interaction::intersects(a.rect, o.rect), "{} overlaps {}", a.title, o.title);
        }
    }
    let mut selected = b.selected();
    selected.sort();
    let mut groups = vec![group("Money").id.clone(), group("People").id.clone()];
    groups.sort();
    assert_eq!(selected, groups, "the new groups are selected");
    assert!(is_idle(&mut b));
    let logged: Vec<String> = b.other.recent_activity(5).unwrap().into_iter().map(|a| a.summary).collect();
    assert_eq!(logged, ["Organized 5 notes into 2 topics"]);

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(stored_rects(&b), before);
    assert_eq!(b.titles().len(), 7);
    assert!(loose.iter().chain([&kept, &fixed]).all(|id| b.other.node(id).unwrap().is_some()));
}

#[gpui::test]
fn a_reply_with_unknown_ids_and_a_one_note_topic_is_cleaned(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        loose_and_framed(s);
    });
    organizing_with(&mut b, &[("Money", &["N1", "N2", "N9"]), ("Alone", &["N3"])]);
    let before = stored_rects(&b);
    b.cx.simulate_keystrokes("secondary-shift-j");
    b.wait(50);

    let graph = b.other.graph().unwrap();
    let groups: Vec<&Node> = graph.nodes.iter().filter(|n| n.kind == NodeKind::Group && n.title != "Fixed").collect();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].title, "Money");
    assert_eq!(graph.nodes.iter().filter(|n| groups[0].frames(n)).count(), 2);
    let n3 = |rects: &[(String, Rect)]| rects.iter().find(|(t, _)| t == "N3").unwrap().1;
    assert_eq!(n3(&stored_rects(&b)), n3(&before), "a note left out stays where it was");
}

#[gpui::test]
fn only_the_selected_loose_notes_are_organized(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(loose_and_framed(s)));
    let (loose, kept, _) = ids.unwrap();
    let seen = organizing_with(&mut b, &[("Some", &["N1", "N2"])]);
    let chosen = [loose[0].clone(), loose[1].clone(), loose[2].clone(), kept];
    b.canvas.update(b.cx, |c, _| c.selection = chosen.into_iter().collect());
    b.cx.simulate_keystrokes("secondary-shift-j");
    b.wait(50);
    assert_eq!(*seen.lock().unwrap(), [["N1", "N2", "N3"]]);
}

#[gpui::test]
fn fewer_than_three_loose_notes_say_so_and_ask_nothing(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        let (loose, ..) = loose_and_framed(s);
        for id in &loose[2..] {
            s.delete_node(id).unwrap();
        }
    });
    let seen = organizing_with(&mut b, &[("Never", &["N1", "N2"])]);
    b.cx.simulate_keystrokes("secondary-shift-j");
    b.wait(50);
    assert!(seen.lock().unwrap().is_empty());
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(&c.thinking, Thinking::Failed(m) if m == "Nothing loose to organize")));
    assert_eq!(b.titles().len(), 4);
}

#[gpui::test]
fn a_failed_organize_shows_claudes_error(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        loose_and_framed(s);
    });
    b.canvas.update(b.cx, |c, _| c.organizer = Arc::new(|_| Err(anyhow::anyhow!("Claude found no topics"))));
    b.cx.simulate_keystrokes("secondary-shift-j");
    b.wait(50);
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(&c.thinking, Thinking::Failed(m) if m == "Claude found no topics")));
    assert_eq!(b.titles().len(), 7);
}

/// Where the ask field's Organize row sits: the last row of the card that stands on the dock.
fn organize_row() -> Point<Pixels> {
    at(960., 1080. - bottom_bar::HEIGHT - space::XXS - crate::toolbar::CONTROL_HEIGHT / 2.)
}

#[gpui::test]
fn the_ask_field_offers_organizing_only_with_three_loose_notes_in_scope(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(loose_and_framed(s)));
    let (loose, kept, _) = ids.unwrap();
    let seen = organizing_with(&mut b, &[("Money", &["N1", "N2", "N3"])]);

    let select = |b: &mut Bench, chosen: Vec<NodeId>| {
        b.canvas.update(b.cx, |c, _| c.selection = chosen.into_iter().collect());
    };
    select(&mut b, vec![loose[0].clone(), loose[1].clone(), kept.clone()]);
    b.cx.simulate_keystrokes("secondary-j");
    assert!(!b.canvas.read_with(b.cx, |c, _| c.can_organize()), "two loose notes and a framed one");
    b.click(organize_row(), NONE);
    b.wait(50);
    assert!(seen.lock().unwrap().is_empty());
    assert!(b.canvas.read_with(b.cx, |c, _| matches!(c.thinking, Thinking::Choosing(_))), "no row there, the field stays open");
    b.cx.simulate_keystrokes("escape");

    select(&mut b, loose[..3].to_vec());
    b.cx.simulate_keystrokes("secondary-j");
    assert!(b.canvas.read_with(b.cx, |c, _| c.can_organize()));
    b.click(organize_row(), NONE);
    b.wait(50);
    assert_eq!(*seen.lock().unwrap(), [["N1", "N2", "N3"]]);
    assert_eq!(b.titles().len(), 8, "one group was added");
}

#[gpui::test]
fn cmd_shift_j_inside_the_ask_field_organizes_and_closes_it(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        loose_and_framed(s);
    });
    let seen = organizing_with(&mut b, &[("Money", &["N1", "N2"])]);
    b.cx.simulate_keystrokes("secondary-a secondary-j secondary-shift-j");
    b.wait(50);
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert!(is_idle(&mut b));
}

#[gpui::test]
fn an_answer_for_a_board_the_user_left_changes_nothing_and_shows_no_error(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(loose_and_framed(s)));
    let (loose, ..) = ids.unwrap();
    let first = b.canvas.read_with(b.cx, |c, _| c.board_id().clone());
    let second = b.other.create_board("Other").unwrap().id;
    let before = b.other.graph_of(&first).unwrap().nodes.len();
    b.canvas.update_in(b.cx, |c, window, cx| {
        c.thinking = Thinking::Organizing { board: first.clone() };
        c.switch_board(&second, window, cx);
        let topics = vec![think::Topic { title: "Late".into(), notes: vec![0, 1] }];
        c.organized(Ok(topics), loose, window, cx);
    });
    assert_eq!(b.other.graph_of(&first).unwrap().nodes.len(), before);
    assert!(is_idle(&mut b));
}

/// What the MCP server does for a `create_note`: the write, then its row of activity.
fn claude_creates(store: &Store, title: &str, at: (f32, f32)) -> NodeId {
    let before = store.snapshot(&[]).unwrap();
    let node = store.create_note(title, "", Some(at)).unwrap();
    store.set_origin(&node.id, Origin::Claude).unwrap();
    let before = before.with_absent([node.id.clone()]);
    let after = store.snapshot(before.ids()).unwrap();
    store.log_activity(store.board(), &format!("Created “{title}”"), &before, &after).unwrap();
    node.id
}

fn shown_titles(b: &mut Bench) -> Vec<String> {
    let mut titles: Vec<String> = b.canvas.read_with(b.cx, |c, _| c.graph.nodes.iter().map(|n| n.title.clone()).collect());
    titles.sort();
    titles
}

fn freshness(b: &mut Bench, id: &NodeId) -> f32 {
    b.canvas.read_with(b.cx, |c, cx| c.freshness(id, cx))
}

#[gpui::test]
fn a_note_claude_adds_appears_fresh_and_undoes_after_the_users_own_change(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("backspace");
    assert_eq!(b.titles(), ["B"]);

    let made = claude_creates(&b.other, "From Claude", (100., 400.));
    b.wait(450);
    assert_eq!(shown_titles(&mut b), ["B", "From Claude"]);
    assert_eq!(freshness(&mut b, &made), 1.0);
    assert!(b.canvas.read_with(b.cx, |c, _| c.activity_unseen));

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(b.titles(), ["B"], "the first undo takes back what Claude did");
    b.cx.simulate_keystrokes("secondary-shift-z");
    assert_eq!(b.titles(), ["B", "From Claude"]);
    assert_eq!(b.other.node(&made).unwrap().unwrap().origin, Origin::Claude);
    b.cx.simulate_keystrokes("secondary-z secondary-z");
    assert_eq!(b.titles(), ["A", "B"], "the second takes back the user's delete");
}

#[gpui::test]
fn what_claude_did_before_the_app_opened_is_listed_but_not_undone(cx: &mut TestAppContext) {
    let mut old = None;
    let mut b = open(cx, |s| {
        two_notes(s);
        old = Some(claude_creates(s, "Old", (100., 400.)));
    });
    b.other.set_rect(&old.clone().unwrap(), Rect { x: 100., y: 500., w: 280., h: 180. }).unwrap();
    b.wait(450);

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(b.titles(), ["A", "B", "Old"]);
    assert_eq!(freshness(&mut b, &old.unwrap()), 0.0);
    assert!(!b.canvas.read_with(b.cx, |c, _| c.activity_unseen));

    b.canvas.update(b.cx, |c, cx| c.toggle_activity(cx));
    let listed: Vec<String> =
        b.canvas.read_with(b.cx, |c, _| c.activity_rows.iter().map(|row| row.summary.clone()).collect());
    assert_eq!(listed, ["Created “Old”"]);
}

#[gpui::test]
fn an_answer_is_logged_once_and_is_still_one_undo_step(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, bb) = ids.unwrap();
    b.drag(at(150., 150.), at(170., 170.));
    assert_eq!(b.other.node(&a).unwrap().unwrap().rect.x, 120.);

    thinking_with(&mut b, |_| Ok(thoughts(&["Objection"])));
    ask_about_everything(&mut b, "What is missing?");
    b.wait(50);
    // Another process writes, so the next poll looks for activity.
    b.other.update_text(&bb, None, Some("touched")).unwrap();
    b.wait(450);

    let logged: Vec<String> = b.other.activity_after(0).unwrap().into_iter().map(|row| row.summary).collect();
    assert_eq!(logged, ["Answered “What is missing?”"]);
    assert_eq!(b.titles(), ["A", "B", "Objection"]);
    let answer = b.other.graph().unwrap().nodes.into_iter().find(|n| n.title == "Objection").unwrap().id;
    // It arrives under the mist like anything else Claude writes, but it is
    // not news in the activity list: the user asked for it and watched it come.
    let arrived = b.canvas.read_with(b.cx, |c, _| c.fresh.contains_key(&answer));
    assert!(arrived, "the answer wears Claude's mark");
    assert!(!b.canvas.read_with(b.cx, |c, _| c.activity_unseen));

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(b.titles(), ["A", "B"]);
    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(b.other.node(&a).unwrap().unwrap().rect.x, 100., "the next undo is the drag, not the answer again");
}

#[gpui::test]
fn a_fresh_mark_holds_fades_and_is_dropped(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let made = claude_creates(&b.other, "From Claude", (100., 400.));
    b.wait(400);
    assert_eq!(freshness(&mut b, &made), 1.0);
    b.wait(1900);
    assert_eq!(freshness(&mut b, &made), 1.0);
    b.wait(600);
    assert_eq!(freshness(&mut b, &made), 0.5);
    assert!(b.canvas.read_with(b.cx, |c, _| c.fresh_timer.is_some()));
    b.wait(600);
    assert_eq!(freshness(&mut b, &made), 0.0);
    assert!(b.canvas.read_with(b.cx, |c, _| c.fresh.is_empty() && c.fresh_timer.is_none()), "nothing is left repainting");
}

#[gpui::test]
fn a_card_claude_writes_wears_the_mist_not_the_glow_and_the_mist_lifts_with_the_mark(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let made = claude_creates(&b.other, "From Claude", (100., 400.));
    b.wait(400);
    let look = |b: &mut Bench| {
        let id = made.clone();
        b.canvas.read_with(b.cx, |c, cx| c.fresh_look(c.node(&id).unwrap(), cx))
    };
    assert!(matches!(look(&mut b), Fresh::Mist(m) if m.lift == 0.0 && !m.still), "covered while it arrives");
    b.wait(2000);
    assert!(matches!(look(&mut b), Fresh::Mist(m) if m.lift > 0.0 && m.lift < 1.0), "lifting");
    b.wait(1000);
    assert_eq!(look(&mut b), Fresh::No);
}

#[gpui::test]
fn what_ask_claude_writes_arrives_under_the_mist_too(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        two_notes(s);
    });
    thinking_with(&mut b, |_| Ok(thoughts(&["Objection"])));
    ask_about_everything(&mut b, "What is missing?");
    b.wait(50);
    let look = b.canvas.read_with(b.cx, |c, cx| {
        let made = c.graph.nodes.iter().find(|n| n.title == "Objection").unwrap();
        c.fresh_look(made, cx)
    });
    assert!(matches!(look, Fresh::Mist(m) if m.lift == 0.0), "{look:?}");
    b.wait(3500);
    assert!(b.canvas.read_with(b.cx, |c, _| c.fresh.is_empty() && c.fresh_timer.is_none()), "and lifts like any other");
}

#[gpui::test]
fn with_less_motion_the_mist_is_still_and_the_mark_does_not_fade(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.cx.update(|_, cx| cx.set_reduce_motion(true));
    let made = claude_creates(&b.other, "From Claude", (100., 400.));
    b.wait(2500);
    let look = b.canvas.read_with(b.cx, |c, cx| c.fresh_look(c.node(&made).unwrap(), cx));
    assert!(matches!(look, Fresh::Mist(m) if m.still && m.lift == 0.0 && m.drift == 0.0 && m.strength == 0.7));
}

#[gpui::test]
fn claudes_mark_reserves_more_room_than_the_old_sparkle(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let width = b.cx.update(|window, cx| card_text::mark_width(window, cx));
    assert!(width > card_text::PROGRESS.size + card_text::MARK_GAP, "the sparkle, the gap and the name: {width}");
}

#[gpui::test]
fn with_less_motion_a_fresh_mark_stays_whole_then_goes(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.cx.update(|_, cx| cx.set_reduce_motion(true));
    let made = claude_creates(&b.other, "From Claude", (100., 400.));
    b.wait(400);
    b.wait(2900);
    assert_eq!(freshness(&mut b, &made), 1.0);
    b.wait(200);
    assert!(b.canvas.read_with(b.cx, |c, _| c.fresh.is_empty() && c.fresh_timer.is_none()));
}

#[gpui::test]
fn pressing_a_row_of_activity_selects_its_nodes_and_brings_them_into_view(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let far = claude_creates(&b.other, "Far", (5000., 4000.));
    let other_board = b.other.create_board("Other").unwrap().id;
    let mut there = Store::open(b._dir.path()).unwrap();
    there.use_board(&other_board).unwrap();
    let elsewhere = claude_creates(&there, "Elsewhere", (0., 0.));
    b.wait(450);

    b.canvas.update(b.cx, |c, cx| c.toggle_activity(cx));
    let rows: Vec<(i64, String)> =
        b.canvas.read_with(b.cx, |c, _| c.activity_rows.iter().map(|row| (row.seq, row.summary.clone())).collect());
    assert_eq!(rows, [(2, "Created “Elsewhere”".to_owned()), (1, "Created “Far”".to_owned())]);
    assert!(!b.canvas.read_with(b.cx, |c, _| c.activity_unseen), "opening the list is looking at it");

    b.canvas.update_in(b.cx, |c, window, cx| c.show_activity(1, window, cx));
    b.wait(400);
    b.assert_selected(&[&far]);
    let (camera, rect, open) = b.canvas.read_with(b.cx, |c, _| (c.camera, c.node(&far).unwrap().rect, c.popover == Some(Popover::Activity)));
    assert_ne!(camera, Camera::default());
    let on = camera.rect_to_screen(rect);
    assert!(on.left() >= px(0.) && on.right() <= px(1920.) && on.top() >= px(0.) && on.bottom() <= px(1080.), "{on:?}");
    assert!(!open, "the list gets out of the way");

    b.canvas.update(b.cx, |c, cx| c.toggle_activity(cx));
    b.canvas.update_in(b.cx, |c, window, cx| c.show_activity(2, window, cx));
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.board_id().clone()), other_board);
    b.assert_selected(&[&elsewhere]);
}

#[gpui::test]
fn escape_a_press_outside_and_the_shortcuts_each_close_the_activity_list(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    b.click(at(150., 150.), NONE);
    let is_open = |b: &mut Bench| b.canvas.read_with(b.cx, |c, _| c.popover == Some(Popover::Activity));

    b.canvas.update(b.cx, |c, cx| c.toggle_activity(cx));
    assert!(is_open(&mut b));
    b.cx.simulate_keystrokes("escape");
    assert!(!is_open(&mut b));
    b.assert_selected(&[&a]);

    b.canvas.update(b.cx, |c, cx| c.toggle_activity(cx));
    b.click(at(900., 600.), NONE);
    assert!(!is_open(&mut b));

    b.canvas.update(b.cx, |c, cx| c.toggle_activity(cx));
    b.canvas.update(b.cx, |c, cx| c.toggle_shortcuts(cx));
    assert!(!is_open(&mut b));
    b.canvas.update(b.cx, |c, cx| c.toggle_activity(cx));
    assert!(b.canvas.read_with(b.cx, |c, _| c.popover == Some(Popover::Activity)), "one popover at a time");
}

/// Finishes `id`'s capture with a page screenshot the shape headless Chrome takes.
fn finish_page_capture(b: &mut Bench, id: &NodeId) {
    assert_eq!(b.other.claim_capture().unwrap().map(|(claimed, _)| claimed), Some(id.clone()));
    let shot = b.other.shot_path(id, "png");
    std::fs::write(&shot, png(1280, 800)).unwrap();
    b.other.finish_capture(id, Ok(Some(shot)), Some("A page with a title"), None).unwrap();
    b.wait(450);
}

fn assert_apart(b: &mut Bench, first: &NodeId, second: &NodeId) {
    let drawn = |b: &mut Bench, id: &NodeId| b.canvas.read_with(b.cx, |c, _| c.node(id).unwrap().rect);
    let stored = |b: &Bench, id: &NodeId| b.other.node(id).unwrap().unwrap().rect;
    let (a, z) = (drawn(b, first), drawn(b, second));
    assert!(a.h > LINK_SIZE.1, "the first card was fitted to its picture: {a:?}");
    assert!(!crate::interaction::intersects(a, z), "drawn cards overlap: {a:?} {z:?}");
    let (a, z) = (stored(b, first), stored(b, second));
    assert!(!crate::interaction::intersects(a, z), "stored cards overlap: {a:?} {z:?}");
    assert!(z.y - (a.y + a.h) >= brain_core::GAP - 0.5, "the gap the MCP left stays: {a:?} {z:?}");
}

/// Two links added in a row, as the MCP's `add_link` does, with the app closed.
#[gpui::test]
fn two_links_added_while_the_app_is_closed_never_overlap_once_captured(cx: &mut TestAppContext) {
    let mut ids = Vec::new();
    let mut b = open(cx, |s| {
        ids.push(s.create_link("https://one.example", None, "", None).unwrap().id);
        ids.push(s.create_link("https://two.example", None, "", None).unwrap().id);
    });
    assert_apart(&mut b, &ids[0], &ids[1]);
    finish_page_capture(&mut b, &ids[0]);
    finish_page_capture(&mut b, &ids[1]);
    assert_apart(&mut b, &ids[0], &ids[1]);
}

/// The same with the app open and both added before it reloads.
#[gpui::test]
fn two_links_added_while_the_app_is_open_never_overlap_once_captured(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    let first = b.other.create_link("https://one.example", None, "", None).unwrap().id;
    let second = b.other.create_link("https://two.example", None, "", None).unwrap().id;
    b.wait(600);
    finish_page_capture(&mut b, &first);
    finish_page_capture(&mut b, &second);
    assert_apart(&mut b, &first, &second);
}

/// What the MCP server does for an `add_note` with `inbox` set.
fn to_inbox(b: &Bench, title: &str) -> NodeId {
    let mut store = Store::open(b._dir.path()).unwrap();
    store.use_board(&BoardId::inbox()).unwrap();
    store.create_note(title, "", None).unwrap().id
}

fn inbox_titles(b: &mut Bench) -> Vec<String> {
    b.canvas.read_with(b.cx, |c, _| c.inbox.iter().map(|n| n.title.clone()).collect())
}

fn view_center(b: &mut Bench) -> (f32, f32) {
    let size = b.cx.update(|window, _| window.viewport_size());
    (f32::from(size.width) / 2.0, f32::from(size.height) / 2.0)
}

#[gpui::test]
fn an_item_added_to_the_inbox_by_another_connection_shows_up_after_a_poll(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    assert!(inbox_titles(&mut b).is_empty());

    to_inbox(&b, "Later");
    b.wait(450);
    assert_eq!(inbox_titles(&mut b), ["Later"]);
    assert_eq!(shown_titles(&mut b), ["A", "B"], "the board itself is untouched");
}

#[gpui::test]
fn pressing_an_inbox_item_places_it_at_the_center_of_the_view_and_selects_it(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let item = to_inbox(&b, "Later");
    b.wait(450);
    b.click(at(150., 150.), NONE);
    b.canvas.update(b.cx, |c, cx| c.toggle_inbox(cx));

    b.canvas.update_in(b.cx, |c, window, cx| c.place_inbox_item(&item, None, window, cx));
    let node = b.other.node(&item).unwrap().unwrap();
    let (cx_, cy) = view_center(&mut b);
    assert_eq!(node.board, b.canvas.read_with(b.cx, |c, _| c.board_id().clone()));
    assert_eq!((node.rect.x, node.rect.y), (cx_ - NOTE_SIZE.0 / 2.0, cy - NOTE_SIZE.1 / 2.0));
    b.assert_selected(&[&item]);
    assert!(inbox_titles(&mut b).is_empty());
    assert!(b.canvas.read_with(b.cx, |c, _| c.popover == Some(Popover::Inbox)), "the list stays open for the next one");
}

#[gpui::test]
fn an_item_pressed_while_the_center_is_taken_lands_clear_of_every_node(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        s.create_note("Wall", "", Some((0., 0.))).unwrap();
    });
    let (cx_, cy) = view_center(&mut b);
    let wall = b.other.graph().unwrap().nodes.remove(0).id;
    b.other.set_rect(&wall, Rect { x: cx_ - 400., y: cy - 300., w: 800., h: 600. }).unwrap();
    let item = to_inbox(&b, "Later");
    b.wait(450);

    b.canvas.update_in(b.cx, |c, window, cx| c.place_inbox_item(&item, None, window, cx));
    let (wall, node) = (b.other.node(&wall).unwrap().unwrap().rect, b.other.node(&item).unwrap().unwrap().rect);
    let apart = |a: Rect, b: Rect| a.x + a.w + brain_core::GAP <= b.x
            || b.x + b.w + brain_core::GAP <= a.x
            || a.y + a.h + brain_core::GAP <= b.y
            || b.y + b.h + brain_core::GAP <= a.y;
    assert!(apart(wall, node), "{wall:?} {node:?}");
}

#[gpui::test]
fn undoing_a_placement_puts_the_item_back_in_the_inbox(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let item = to_inbox(&b, "Later");
    b.wait(450);
    b.canvas.update_in(b.cx, |c, window, cx| c.place_inbox_item(&item, None, window, cx));
    assert_eq!(shown_titles(&mut b), ["A", "B", "Later"]);

    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(shown_titles(&mut b), ["A", "B"]);
    assert_eq!(inbox_titles(&mut b), ["Later"]);
    assert!(b.other.node(&item).unwrap().unwrap().board.is_inbox());

    b.cx.simulate_keystrokes("secondary-shift-z");
    assert_eq!(shown_titles(&mut b), ["A", "B", "Later"]);
    assert!(inbox_titles(&mut b).is_empty());
}

#[gpui::test]
fn dropping_an_inbox_item_centers_it_under_the_pointer(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let item = to_inbox(&b, "Later");
    b.wait(450);

    // The drop listener reads the pointer, as it does for a file dropped from Finder.
    b.cx.simulate_mouse_move(at(700., 500.), None, NONE);
    b.canvas.update_in(b.cx, |c, window, cx| {
        let at = c.camera.to_world(window.mouse_position());
        c.place_inbox_item(&item, Some(at), window, cx);
    });
    let node = b.other.node(&item).unwrap().unwrap();
    assert_eq!((node.rect.x, node.rect.y), (700. - NOTE_SIZE.0 / 2.0, 500. - NOTE_SIZE.1 / 2.0));
    b.assert_selected(&[&item]);
}

#[gpui::test]
fn cmd_i_toggles_the_inbox_and_it_shares_the_popover_slot(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let is_open = |b: &mut Bench| b.canvas.read_with(b.cx, |c, _| c.popover == Some(Popover::Inbox));

    b.cx.simulate_keystrokes("secondary-i");
    assert!(is_open(&mut b));
    b.canvas.update(b.cx, |c, cx| c.toggle_shortcuts(cx));
    assert!(!is_open(&mut b), "one popover at a time");
    b.cx.simulate_keystrokes("secondary-i");
    b.cx.simulate_keystrokes("escape");
    assert!(!is_open(&mut b));
    b.cx.simulate_keystrokes("secondary-i");
    b.click(at(900., 600.), NONE);
    assert!(!is_open(&mut b), "a press on the canvas closes it");
}

#[gpui::test]
fn a_search_hit_in_the_inbox_opens_the_inbox_instead_of_switching_board(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let board = b.canvas.read_with(b.cx, |c, _| c.board_id().clone());
    let item = to_inbox(&b, "Zebra later");
    b.wait(450);

    b.cx.simulate_keystrokes("secondary-k");
    b.cx.simulate_input("zebra");
    let elsewhere = b.canvas.read_with(b.cx, |c, _| c.palette.as_ref().unwrap().rows[0].elsewhere.clone());
    assert_eq!(elsewhere.as_deref(), Some("Inbox"));
    b.cx.simulate_keystrokes("enter");
    assert!(b.canvas.read_with(b.cx, |c, _| c.palette.is_none() && c.popover == Some(Popover::Inbox)));
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.board_id().clone()), board);
    assert!(b.other.node(&item).unwrap().unwrap().board.is_inbox());
}

#[gpui::test]
fn an_activity_row_about_the_inbox_opens_the_inbox(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let mut store = Store::open(b._dir.path()).unwrap();
    store.use_board(&BoardId::inbox()).unwrap();
    let before = store.snapshot(&[]).unwrap();
    let node = store.create_note("Later", "", None).unwrap();
    let before = before.with_absent([node.id.clone()]);
    let after = store.snapshot(before.ids()).unwrap();
    let seq = store.log_activity(store.board(), "Added “Later” to the inbox", &before, &after).unwrap();
    b.wait(450);

    b.canvas.update(b.cx, |c, cx| c.toggle_activity(cx));
    b.canvas.update_in(b.cx, |c, window, cx| c.show_activity(seq, window, cx));
    assert!(b.canvas.read_with(b.cx, |c, _| c.popover == Some(Popover::Inbox)));
}

fn map_of(b: &mut Bench) -> Map {
    b.canvas.update_in(b.cx, |c, window, cx| c.minimap(window, cx)).expect("the minimap is on")
}

/// Where the world point `p` lands on screen now.
fn on_screen(b: &mut Bench, p: World) -> Point<Pixels> {
    b.canvas.read_with(b.cx, |c, _| c.camera.to_screen(p))
}

#[gpui::test]
fn pressing_the_minimap_glides_there_and_dragging_on_it_steers(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        s.create_note("Near", "", Some((100., 100.))).unwrap();
        s.create_note("Far", "", Some((6000., 3000.))).unwrap();
    });
    let middle = at(960., 540.);
    let map = map_of(&mut b);
    let target = map.frame.center();
    let world = map.to_world(target);

    b.press(target, NONE, 1);
    b.wait(1000);
    let landed = on_screen(&mut b, world);
    assert!((landed.x - middle.x).abs() < px(0.5) && (landed.y - middle.y).abs() < px(0.5), "{landed:?}");
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.camera.zoom), 1.0, "the zoom is kept");

    let further = target + point(px(30.), px(10.));
    b.cx.simulate_mouse_move(further, MouseButton::Left, NONE);
    let steered = on_screen(&mut b, map.to_world(further));
    assert!((steered.x - middle.x).abs() < px(0.5) && (steered.y - middle.y).abs() < px(0.5), "{steered:?}");
    b.release(further);
    b.assert_selected(&[]);
}

#[gpui::test]
fn a_hidden_minimap_takes_no_presses(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let spot = map_of(&mut b).frame.center();
    b.cx.update(|_, cx| minimap::set_shown(false, cx));
    assert!(b.canvas.update_in(b.cx, |c, window, cx| c.minimap(window, cx)).is_none());
    b.click(spot, NONE);
    assert_eq!(b.canvas.read_with(b.cx, |c, _| c.camera), Camera::default());
}

fn camera(b: &mut Bench) -> Camera {
    b.canvas.read_with(b.cx, |c, _| c.camera)
}

fn pan_to(b: &mut Bench, camera: Camera) {
    b.canvas.update(b.cx, |c, cx| {
        c.camera = camera;
        cx.notify();
    });
}

#[gpui::test]
fn control_option_digit_saves_the_view_and_option_digit_glides_back(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let saved = Camera { offset: at(-400., 120.), zoom: 0.5 };
    pan_to(&mut b, saved);
    b.cx.simulate_keystrokes("ctrl-alt-2");
    let board = b.canvas.read_with(b.cx, |c, _| c.board_id().clone());
    let stored = b.other.views(&board).unwrap();
    assert_eq!(stored.iter().map(|v| (v.slot, v.zoom)).collect::<Vec<_>>(), vec![(2, 0.5)]);

    pan_to(&mut b, Camera::default());
    b.cx.simulate_keystrokes("alt-2");
    b.wait(1000);
    let back = camera(&mut b);
    assert_eq!(back.zoom, 0.5);
    assert!((back.offset.x - saved.offset.x).abs() < px(0.5) && (back.offset.y - saved.offset.y).abs() < px(0.5), "{back:?}");

    pan_to(&mut b, Camera::default());
    b.cx.simulate_keystrokes("alt-5");
    b.wait(1000);
    assert_eq!(camera(&mut b), Camera::default(), "an empty slot goes nowhere");

    // What macOS sends for ⌥⇧2 on a US layout: the symbol, with shift taken off.
    b.cx.simulate_keystrokes("alt-@");
    b.wait(1000);
    assert_eq!(camera(&mut b), Camera::default(), "a shifted digit is not a slot");
}

#[gpui::test]
fn option_arrows_step_through_the_views_in_order(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let spots = [(1, Camera { offset: at(0., 0.), zoom: 1.0 }), (4, Camera { offset: at(-900., 0.), zoom: 1.0 })];
    for (slot, spot) in spots {
        pan_to(&mut b, spot);
        b.cx.simulate_keystrokes(&format!("ctrl-alt-{slot}"));
    }
    b.cx.simulate_keystrokes("alt-1");
    b.wait(1000);
    b.cx.simulate_keystrokes("alt-right");
    b.wait(1000);
    assert_eq!(camera(&mut b), spots[1].1);
    b.cx.simulate_keystrokes("alt-right");
    b.wait(1000);
    assert_eq!(camera(&mut b), spots[0].1, "it wraps around to the first");
    b.cx.simulate_keystrokes("alt-left");
    b.wait(1000);
    assert_eq!(camera(&mut b), spots[1].1);
}

#[gpui::test]
fn views_belong_to_their_board(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.cx.simulate_keystrokes("ctrl-alt-1");
    b.canvas.update_in(b.cx, |c, window, cx| c.new_board(window, cx));
    b.cx.simulate_keystrokes("escape");
    assert!(b.canvas.read_with(b.cx, |c, _| c.views.is_empty()));
}

#[gpui::test]
fn saving_from_the_list_takes_the_first_free_slot_and_names_it(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.cx.simulate_keystrokes("ctrl-alt-1");
    b.canvas.update_in(b.cx, |c, window, cx| {
        c.toggle_views(window, cx);
        c.save_new_view(window, cx);
    });
    b.cx.simulate_input("Close-up");
    b.cx.simulate_keystrokes("enter");
    let board = b.canvas.read_with(b.cx, |c, _| c.board_id().clone());
    let names: Vec<(u8, String)> = b.other.views(&board).unwrap().into_iter().map(|v| (v.slot, v.name)).collect();
    assert_eq!(names, vec![(1, String::new()), (2, "Close-up".into())]);
}

#[gpui::test]
fn clicking_save_in_the_views_list_saves_and_opens_its_name(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.canvas.update_in(b.cx, |c, window, cx| c.toggle_views(window, cx));
    b.cx.run_until_parked();
    let row = b.cx.debug_bounds("view-save").expect("the save row is drawn");
    b.click(row.center(), NONE);
    b.cx.run_until_parked();
    assert!(b.canvas.read_with(b.cx, |c, _| c.popover == Some(Popover::Views) && c.renaming_view.is_some()), "the list stays open with the name field");
    b.cx.simulate_input("Overview");
    b.cx.simulate_keystrokes("enter");
    let board = b.canvas.read_with(b.cx, |c, _| c.board_id().clone());
    assert_eq!(b.other.views(&board).unwrap().into_iter().map(|v| v.name).collect::<Vec<_>>(), vec!["Overview"]);
}

fn zoom_to(b: &mut Bench, zoom: f32) {
    b.canvas.update(b.cx, |c, cx| {
        c.camera = Camera { offset: at(40., 80.), zoom };
        cx.notify();
    });
    b.cx.run_until_parked();
}

#[gpui::test]
fn far_out_groups_and_loose_cards_show_their_titles_and_close_up_they_do_not(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        s.create_group("Research", Rect { x: 0., y: 0., w: 1200., h: 800. }).unwrap();
        s.create_note("Inside", "", Some((100., 200.))).unwrap();
        s.create_note("Loose", "", Some((1600., 200.))).unwrap();
    });
    zoom_to(&mut b, 0.25);
    let label = b.cx.debug_bounds("far-label Research").expect("the group's name is drawn far out");
    assert!(label.size.height >= px(crate::style::text::M.line - 0.5), "it keeps its screen size: {label:?}");
    assert!(b.cx.debug_bounds("far-label Loose").is_some(), "a card outside any group keeps its title");
    assert!(b.cx.debug_bounds("far-label Inside").is_none(), "its group's name stands for a card inside it");

    zoom_to(&mut b, 1.0);
    assert!(b.cx.debug_bounds("far-label Research").is_none(), "close up the frame's own header shows it");
    assert!(b.cx.debug_bounds("far-label Loose").is_none());
}

#[gpui::test]
fn far_out_a_title_wraps_inside_its_card_when_it_fits_whole(cx: &mut TestAppContext) {
    let body = (1..=12).map(|i| format!("Line {i}")).collect::<Vec<_>>().join("\n\n");
    let mut b = open(cx, |s| {
        s.create_note("Hamming on style", &body, Some((0., 0.))).unwrap();
    });
    zoom_to(&mut b, 0.3);
    let card = b.canvas.read_with(b.cx, |c, _| c.camera.rect_to_screen(c.graph.nodes[0].rect));
    let label = b.cx.debug_bounds("far-label Hamming on style").expect("the title shows far out");
    let line = px(crate::style::text::XS.line);
    assert!(label.size.height > line + px(0.5), "it wraps past one line: {label:?} {card:?}");
    assert!(card.contains(&label.origin) && label.bottom() <= card.bottom(), "inside the card: {label:?} {card:?}");
}

#[gpui::test]
fn far_out_a_title_that_would_be_cut_inside_goes_whole_under_its_card(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        s.create_note("The Art of Doing Science and Engineering", "", Some((0., 0.))).unwrap();
    });
    zoom_to(&mut b, 0.3);
    let card = b.canvas.read_with(b.cx, |c, _| c.camera.rect_to_screen(c.graph.nodes[0].rect));
    let label = b.cx.debug_bounds("far-label The Art of Doing Science and Engineering").expect("the title shows far out");
    assert!(label.origin.y >= card.bottom(), "under the card: {label:?} {card:?}");
    assert!(label.size.height > px(crate::style::text::XS.line + 0.5), "in two lines: {label:?}");
}

#[gpui::test]
fn far_out_a_narrow_card_s_title_goes_under_it_or_above_when_a_card_is_under(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        s.create_note("Alone", "", Some((0., 0.))).unwrap();
        s.create_note("Crowded", "", Some((2000., 0.))).unwrap();
        s.create_note("Below it", "", Some((2000., 200.))).unwrap();
    });
    zoom_to(&mut b, 0.1);
    let alone = b.canvas.read_with(b.cx, |c, _| c.camera.rect_to_screen(c.graph.nodes.iter().find(|n| n.title == "Alone").unwrap().rect));
    let label = b.cx.debug_bounds("far-label Alone").expect("a card too narrow for its title shows it under it");
    assert!(label.origin.y >= alone.origin.y + alone.size.height, "under the card: {label:?} {alone:?}");
    let crowded = b.canvas.read_with(b.cx, |c, _| c.camera.rect_to_screen(c.graph.nodes.iter().find(|n| n.title == "Crowded").unwrap().rect));
    let label = b.cx.debug_bounds("far-label Crowded").expect("with a card right under it the title goes above");
    assert!(label.bottom() <= crowded.origin.y, "above the card: {label:?} {crowded:?}");
}

#[gpui::test]
fn far_out_an_untitled_card_shows_its_kind(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        s.create_note("", "Only a body", Some((0., 0.))).unwrap();
    });
    let id = b.canvas.read_with(b.cx, |c, _| c.graph.nodes[0].id.clone());
    let icon: &'static str = format!("far-icon {}", id.0).leak();
    zoom_to(&mut b, 0.3);
    assert!(b.cx.debug_bounds(icon).is_some(), "a note icon stands in for the missing title");
    zoom_to(&mut b, 1.0);
    assert!(b.cx.debug_bounds(icon).is_none(), "close up the card shows itself");
}

fn rect_of(b: &Bench, id: &NodeId) -> Rect {
    b.other.node(id).unwrap().unwrap().rect
}

fn drag_with(b: &mut Bench, from: Point<Pixels>, to: Point<Pixels>, modifiers: Modifiers) {
    b.cx.simulate_mouse_move(from, None, NONE);
    b.press(from, NONE, 1);
    b.cx.simulate_mouse_move(to, MouseButton::Left, modifiers);
    b.cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
}

#[gpui::test]
fn a_dragged_note_snaps_to_a_neighbours_edge_unless_control_is_held(cx: &mut TestAppContext) {
    let (mut b, a, moving) = {
        let mut ids = None;
        let b = open(cx, |s| ids = Some(two_notes(s)));
        let (a, moving) = ids.unwrap();
        (b, a, moving)
    };
    let left = rect_of(&b, &a).x;
    let start = rect_of(&b, &moving);
    let grab = at(start.x + 30., start.y + 30.);
    // B sits at x 500; dropping it 4 px right of A's left edge, 300 px lower.
    let off = left + 4. - start.x;
    drag_with(&mut b, grab, grab + point(px(off), px(300.)), NONE);
    assert_eq!(rect_of(&b, &moving).x, left, "it snapped onto A's left edge");

    let now = rect_of(&b, &moving);
    let grab = at(now.x + 30., now.y + 30.);
    drag_with(&mut b, grab, grab + point(px(4.), px(0.)), Modifiers { control: true, ..NONE });
    assert_eq!(rect_of(&b, &moving).x, left + 4., "⌃ drags freely");
}

#[gpui::test]
fn option_command_left_lines_up_left_edges_as_one_undo_step(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| {
        let (a, c) = two_notes(s);
        s.set_rect(&c, Rect { x: 500., y: 400., w: 280., h: 120. }).unwrap();
        ids = Some((a, c));
    });
    let (a, c) = ids.unwrap();
    b.canvas.update(b.cx, |canvas, _| canvas.selection = BTreeSet::from([a.clone(), c.clone()]));
    b.cx.simulate_keystrokes("alt-secondary-left");
    assert_eq!(rect_of(&b, &c).x, rect_of(&b, &a).x);
    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(rect_of(&b, &c).x, 500.);
}

#[gpui::test]
fn aligning_a_group_takes_its_cards_with_it(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| {
        let inside = s.create_note("Inside", "", Some((1040., 340.))).unwrap().id;
        let group = s.create_group("Frame", Rect { x: 1000., y: 300., w: 400., h: 300. }).unwrap().id;
        let lone = s.create_note("Lone", "", Some((0., 0.))).unwrap().id;
        ids = Some((inside, group, lone));
    });
    let (inside, group, lone) = ids.unwrap();
    b.canvas.update(b.cx, |canvas, _| canvas.selection = BTreeSet::from([group.clone(), lone.clone(), inside.clone()]));
    assert_eq!(b.canvas.read_with(b.cx, |canvas, _| canvas.arrange_count()), 2, "the card in the selected group is not a unit of its own");
    b.cx.simulate_keystrokes("alt-secondary-up");
    assert_eq!(rect_of(&b, &group).y, 0.);
    assert_eq!(rect_of(&b, &inside).y, 40., "it kept its place in the frame");
}

#[gpui::test]
fn distributing_three_notes_evens_their_gaps(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| {
        let a = s.create_note("A", "", Some((0., 0.))).unwrap().id;
        let m = s.create_note("M", "", Some((400., 0.))).unwrap().id;
        let z = s.create_note("Z", "", Some((1200., 0.))).unwrap().id;
        ids = Some((a, m, z));
    });
    let (a, m, z) = ids.unwrap();
    b.canvas.update_in(b.cx, |canvas, window, cx| {
        canvas.selection = BTreeSet::from([a.clone(), m.clone(), z.clone()]);
        canvas.distribute_selection(Axis::X, window, cx);
    });
    let (ra, rm, rz) = (rect_of(&b, &a), rect_of(&b, &m), rect_of(&b, &z));
    assert_eq!(rm.x - (ra.x + ra.w), rz.x - (rm.x + rm.w));
}

fn shape_at(b: &Bench, i: usize) -> Node {
    b.other.graph().unwrap().nodes.into_iter().filter(|n| matches!(n.kind, NodeKind::Shape { .. })).nth(i).expect("a shape exists")
}

fn tool(b: &mut Bench) -> Tool {
    b.canvas.read_with(b.cx, |c, _| c.tool)
}

#[gpui::test]
fn a_tool_key_then_a_click_places_a_default_sized_shape_and_spends_the_tool(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.cx.simulate_keystrokes("r");
    assert_eq!(tool(&mut b), Tool::Shape(Form::Rect));
    b.click(at(400., 300.), NONE);
    let shape = shape_at(&b, 0);
    assert_eq!(shape.kind, NodeKind::Shape { form: Form::Rect });
    assert_eq!(shape.rect, Rect { x: 320., y: 252., w: 160., h: 96. });
    b.assert_selected(&[&shape.id]);
    assert_eq!(tool(&mut b), Tool::Select);
}

#[gpui::test]
fn dragging_with_the_ellipse_tool_makes_an_ellipse_of_that_rect(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.cx.simulate_keystrokes("o");
    b.drag(at(500., 400.), at(300., 250.));
    let shape = shape_at(&b, 0);
    assert_eq!(shape.kind, NodeKind::Shape { form: Form::Ellipse });
    assert_eq!(shape.rect, Rect { x: 300., y: 250., w: 200., h: 150. });
}

#[gpui::test]
fn the_note_tool_makes_a_note_where_it_is_clicked(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.cx.simulate_keystrokes("n");
    b.click(at(600., 400.), NONE);
    let notes: Vec<Node> = b.other.graph().unwrap().nodes.into_iter().filter(|n| n.kind == NodeKind::Note).collect();
    assert_eq!(notes.len(), 1);
    assert_eq!((notes[0].rect.x, notes[0].rect.y, notes[0].rect.w), (460., 310., 280.));
    assert_eq!(tool(&mut b), Tool::Select);
}

#[gpui::test]
fn letters_typed_into_a_shapes_title_do_not_pick_tools(cx: &mut TestAppContext) {
    let mut b = open(cx, |_| {});
    b.cx.simulate_keystrokes("d");
    b.click(at(400., 300.), NONE);
    b.cx.simulate_keystrokes("r o v c escape");
    assert_eq!(tool(&mut b), Tool::Select);
    assert_eq!(shape_at(&b, 0).title, "rovc");
}

#[gpui::test]
fn escape_drops_the_tool_before_anything_else(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.click(at(150., 150.), NONE);
    b.cx.simulate_keystrokes("c");
    assert_eq!(tool(&mut b), Tool::Connector);
    b.cx.simulate_keystrokes("escape");
    assert_eq!(tool(&mut b), Tool::Select);
    b.assert_selected(&[&b.other.graph().unwrap().nodes[0].id]);
}

#[gpui::test]
fn the_selection_bar_colors_every_selected_node_and_undo_restores_automatic(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.cx.simulate_keystrokes("secondary-a");
    b.cx.run_until_parked();
    let blue = b.cx.debug_bounds("color-blue").expect("the bar is drawn over the selection");
    b.click(blue.center(), NONE);
    let colors = |b: &Bench| b.other.graph().unwrap().nodes.into_iter().map(|n| n.color).collect::<Vec<_>>();
    assert_eq!(colors(&b), [Some(Hue::Blue), Some(Hue::Blue)]);
    b.cx.simulate_keystrokes("secondary-z");
    assert_eq!(colors(&b), [None, None]);
}

#[gpui::test]
fn the_selection_bar_changes_a_shapes_form(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        s.create_shape(Form::Rect, "", Some((100., 200.))).unwrap();
    });
    b.click(at(150., 250.), NONE);
    b.cx.run_until_parked();
    let diamond = b.cx.debug_bounds("form-diamond").expect("a shape offers forms");
    b.click(diamond.center(), NONE);
    assert_eq!(shape_at(&b, 0).kind, NodeKind::Shape { form: Form::Diamond });
}

#[gpui::test]
fn a_shape_resizes_freely_down_to_48(cx: &mut TestAppContext) {
    let mut b = open(cx, |s| {
        s.create_shape(Form::Ellipse, "", Some((100., 200.))).unwrap();
    });
    b.click(at(150., 250.), NONE);
    b.drag(at(255., 295.), at(295., 345.));
    assert_eq!(shape_at(&b, 0).rect, Rect { x: 100., y: 200., w: 200., h: 146. });
    b.drag(at(295., 340.), at(0., 0.));
    let rect = shape_at(&b, 0).rect;
    assert_eq!((rect.w, rect.h), (48., 48.));
}

#[gpui::test]
fn the_inbox_count_moves_nothing_beside_it(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    let trash = |b: &mut Bench| b.cx.debug_bounds("trash-button").expect("the trash button is drawn");
    let empty = trash(&mut b);
    to_inbox(&b, "First");
    b.wait(450);
    assert_eq!(trash(&mut b), empty, "one waiting item");
    for i in 0..9 {
        to_inbox(&b, &format!("More {i}"));
    }
    b.wait(450);
    assert_eq!(trash(&mut b), empty, "ten waiting items");
}

#[gpui::test]
fn the_ask_claude_button_keeps_its_size_through_its_states(cx: &mut TestAppContext) {
    let mut ids = None;
    let mut b = open(cx, |s| ids = Some(two_notes(s)));
    let (a, _) = ids.unwrap();
    let board = b.canvas.read_with(b.cx, |c, _| c.board_id().clone());
    b.click(at(150., 150.), NONE);
    b.wait(300);
    let button = |b: &mut Bench| {
        let bounds = b.cx.debug_bounds("ask-claude-button").expect("the Ask Claude button is drawn");
        (bounds.origin.x, bounds.size.width)
    };
    let idle = button(&mut b);
    for state in [
        Thinking::Running { board: board.clone(), anchor: Rect { x: 0., y: 0., w: 10., h: 10. }, sources: vec![a.clone()], from: Vec::new(), label: String::new() },
        Thinking::Organizing { board: board.clone() },
    ] {
        b.canvas.update(b.cx, |c, cx| {
            c.thinking = state;
            cx.notify();
        });
        b.wait(300);
        assert_eq!(button(&mut b), idle, "the same box while Claude works");
    }
}

#[gpui::test]
fn arrange_and_the_lists_open_one_at_a_time(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.cx.simulate_keystrokes("secondary-a");
    let on = |b: &mut Bench, it: &'static str| b.cx.debug_bounds(it).unwrap_or_else(|| panic!("{it} is drawn")).center();
    let state = |b: &mut Bench| b.canvas.read_with(b.cx, |c, _| (c.arrange_open, c.popover));
    let arrange = on(&mut b, "arrange-button");
    let inbox = on(&mut b, "inbox-button");
    b.click(arrange, NONE);
    assert_eq!(state(&mut b), (true, None));
    b.click(inbox, NONE);
    assert_eq!(state(&mut b), (false, Some(Popover::Inbox)));
    b.click(arrange, NONE);
    assert_eq!(state(&mut b), (true, None));
}

#[gpui::test]
fn escape_closes_an_open_list_before_it_drops_the_tool(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.cx.simulate_keystrokes("n");
    b.cx.simulate_keystrokes("secondary-i");
    let state = |b: &mut Bench| b.canvas.read_with(b.cx, |c, _| (c.tool, c.popover));
    assert_eq!(state(&mut b), (Tool::Note, Some(Popover::Inbox)));
    b.cx.simulate_keystrokes("escape");
    assert_eq!(state(&mut b), (Tool::Note, None));
    b.cx.simulate_keystrokes("escape");
    assert_eq!(state(&mut b), (Tool::Select, None));
}

#[gpui::test]
fn after_the_first_tooltip_the_next_ones_do_not_wait(cx: &mut TestAppContext) {
    use crate::toolbar::{TOOLTIP_DELAY, tooltip_delay};
    let mut b = open(cx, two_notes_only);
    let on = |b: &mut Bench, it: &'static str| b.cx.debug_bounds(it).unwrap_or_else(|| panic!("{it} is drawn")).center();
    let delay = |b: &mut Bench| b.cx.update(|_, cx| tooltip_delay(cx));
    let (inbox, activity) = (on(&mut b, "inbox-button"), on(&mut b, "activity-button"));
    b.cx.simulate_mouse_move(inbox, None, NONE);
    b.wait(400);
    assert_eq!(delay(&mut b), TOOLTIP_DELAY, "the first waits");
    b.wait(200);
    assert_eq!(delay(&mut b), Duration::ZERO, "one is up");
    b.cx.simulate_mouse_move(activity, None, NONE);
    b.wait(1000);
    assert_eq!(delay(&mut b), Duration::ZERO, "the next is up, and the last one closing did not end it");
    b.cx.simulate_mouse_move(at(400., 300.), None, NONE);
    b.wait(200);
    assert_eq!(delay(&mut b), Duration::ZERO, "it has only just closed");
    b.wait(200);
    assert_eq!(delay(&mut b), TOOLTIP_DELAY, "the bar was left");

    b.cx.simulate_mouse_move(inbox, None, NONE);
    b.wait(600);
    b.click(inbox, NONE);
    assert_eq!(delay(&mut b), TOOLTIP_DELAY, "a press ends it");
}

#[gpui::test]
fn a_failure_stays_while_the_pointer_is_on_it(cx: &mut TestAppContext) {
    let mut b = open(cx, two_notes_only);
    b.canvas.update_in(b.cx, |c, window, cx| {
        c.fail("Claude could not be reached".into(), window, cx);
        cx.notify();
    });
    b.wait(50);
    let message = b.cx.debug_bounds("failure").expect("the message is drawn").center();
    b.cx.simulate_mouse_move(message, None, NONE);
    let failed = |b: &mut Bench| b.canvas.read_with(b.cx, |c, _| matches!(c.thinking, Thinking::Failed(_)));
    b.wait(20_000);
    assert!(failed(&mut b), "it waits for its reader");
    b.cx.simulate_mouse_move(at(400., 300.), None, NONE);
    b.wait(1_000);
    assert!(failed(&mut b), "it lingers");
    b.wait(1_500);
    assert!(!failed(&mut b), "then it goes");
}
