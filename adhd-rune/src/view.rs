//! What the window shows: the panes and their dividers, and the boxes that float over them.

use rune::{Cursor, Cx, Drag, El, Phase, TextStyle, Tx, col, el, grid, row, text};

use crate::fx::{ACCENTS, rgb};
use crate::layout::{Axis, Divider, PaneId, Rect};
use crate::pane::Pane;
use crate::screen::{BACKGROUND, Rgb, color};
use crate::{Confirm, FOOT, HEAD, Mode, PAD, PathBuf, State, chrome, gfx, pad, panel, splash};

/// `main.cpp`: `COLORREF ... ink=RGB(255,117,186)`.
const ACCENT: Rgb = [255, 117, 186];
/// `main.cpp` `drawToast`: border, fill and text of floating boxes.
pub const BOX_EDGE: Rgb = [0x58, 0x46, 0x74];
pub const BOX_FILL: Rgb = [0x1d, 0x17, 0x33];
pub const BOX_TEXT: Rgb = [0xf7, 0xf3, 0xff];

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let insets = cx.chrome_insets();
    s.insets.set((insets.leading, insets.trailing));
    let software = |gpu: &rune::gpu::AdapterInfo| gpu.device_type == rune::gpu::DeviceType::Cpu;
    s.no_gpu.set(cx.gpu_adapter_info().is_some_and(software));
    cx.caption_color(color(BOX_TEXT));
    let mut root = el()
        .w_full()
        .h_full()
        .fill(color(BACKGROUND))
        .on_layout_tx(|s: &mut State, [_, _, w, h], tx: &mut Tx| s.resized(w, h, tx.scale()));
    if let Some(msg) = &s.error {
        return root.child(
            text(msg.clone())
                .color(color(ACCENT))
                .absolute(PAD, HEAD + PAD),
        );
    }
    for id in s.visible() {
        // Before the first layout a pane has no place yet.
        if let Some(pane) = s.panes.get(&id).filter(|p| p.rect.w > 0.0) {
            root = root.child(pane_view(s, id, pane));
        }
    }
    for divider in &s.dividers {
        root = root.child(divider_view(divider));
    }
    // Everything up to here is the page the effects redraw with their light.
    let slot = |mark| el().absolute(0.0, 0.0).w_full().h_full().effect(mark);
    root = root
        .child(slot(gfx::PAGE))
        .child(chrome::tabs(s))
        .child(chrome::footer(s))
        .child(slot(gfx::CHROME));
    if s.pad.open {
        root = root.child(pad::view(s));
    }
    let hint = match s.mode {
        Mode::Prefix => {
            Some("PREFIX   v right   - down   hjkl focus   r resize   z zoom   x close")
        }
        Mode::Resize => Some("RESIZE   hjkl or arrows   Esc done"),
        Mode::Shell => None,
    };
    if let Some(hint) = hint {
        root = root.child(floating(hint.into(), s.area, true));
    }
    if let Some(toast) = &s.toast {
        root = root.child(floating(toast.text.clone(), s.area, false));
    }
    if s.panel.open {
        root = root.child(panel::view(s));
    }
    if let Some(confirm) = &s.confirm {
        root = root.child(confirm_view(confirm));
    }
    if let Some(from) = s.splash {
        root = root.child(splash::view(s, s.time - from));
    }
    root
}

fn pane_view(s: &State, id: PaneId, pane: &Pane) -> El {
    let (cw, ch, _) = s.cell();
    let focused = s.layout().focus() == id;
    let Rect { x, y, w, h } = pane.rect;
    let inset = pane.inset;
    let mut view = el()
        .key(format!("pane-{id}"))
        .absolute(x, y)
        .size(w, h)
        .cursor(Cursor::Text)
        .on_drag(move |s: &mut State, d: &mut Drag, tx| s.drag(id, d, tx))
        .on_secondary_press(move |s: &mut State, _, tx| s.secondary(id, tx))
        .on_wheel(move |s: &mut State, e, tx| s.wheel(id, e, tx))
        .on_drop_files(move |s: &mut State, files: &[PathBuf], tx| s.dropped(id, files, tx));
    if s.layout().framed() {
        view = view.radius(6.0).border(
            1.0,
            color(if focused {
                rgb(ACCENTS[s.fx.scene()])
            } else {
                BOX_EDGE
            }),
        );
    }
    view = view.child(el().absolute(inset, inset).child(grid(
        pane.size.cols,
        cw,
        ch,
        pane.rows.clone(),
    )));
    view
}

/// The gap between two panes; dragging it shares the space out again.
fn divider_view(divider: &Divider) -> El {
    let Divider {
        path,
        axis,
        rect,
        ratio,
        len,
    } = divider.clone();
    el().key(format!("divider-{path:?}"))
        .absolute(rect.x, rect.y)
        .size(rect.w, rect.h)
        .cursor(if axis == Axis::Row {
            Cursor::ResizeEw
        } else {
            Cursor::ResizeNs
        })
        .on_drag(move |s: &mut State, d: &mut Drag, tx| {
            tx.instant();
            if d.phase == Phase::Down {
                d.data = ratio;
            }
            let moved = if axis == Axis::Row { d.dx } else { d.dy };
            let want = if d.cancelled() {
                d.data
            } else {
                d.data + moved / len
            };
            s.layout_mut().set_ratio(&path, want);
            s.arrange();
        })
}

pub fn label(size: f32) -> TextStyle {
    TextStyle::new(size, 600.0)
}

/// `main.cpp` `drawToast`: a box with an accent mark at the right, at the top or the bottom.
fn floating(message: String, (w, h): (f32, f32), bottom: bool) -> El {
    let y = if bottom {
        (h - FOOT - 54.0).max(0.0)
    } else {
        HEAD + 12.0
    };
    row()
        .absolute(0.0, y)
        .size(w, 42.0)
        .justify_end()
        .px(14.0)
        .child(
            row()
                .h(42.0)
                .items_center()
                .px(12.0)
                .gap(9.0)
                .radius(10.0)
                .border(1.0, color(BOX_EDGE))
                .fill(color(BOX_FILL))
                .child(el().size(3.0, 18.0).fill(color(ACCENT)))
                .child(text(message).font(label(13.0)).color(color(BOX_TEXT))),
        )
}

/// ADHD asks this in a Windows message box, where No is the default too.
fn confirm_view(c: &Confirm) -> El {
    let button = |name: &'static str, on: bool, yes: bool| {
        el().key(name)
            .px(18.0)
            .py(7.0)
            .radius(7.0)
            .border(1.0, color(if on { ACCENT } else { BOX_EDGE }))
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut State, tx: &mut Tx| {
                tx.instant();
                s.answer(yes);
            })
            .child(text(name).font(label(13.0)).color(color(BOX_TEXT)))
    };
    let question = "Multiple lines can run commands immediately. Paste them?";
    col()
        .key("confirm")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .hit()
        .items_center()
        .justify_center()
        .fill(color([5, 3, 20]).alpha(0.55))
        .child(
            col()
                .padding(20.0)
                .gap(16.0)
                .radius(10.0)
                .border(1.0, color(BOX_EDGE))
                .fill(color(BOX_FILL))
                .child(text(question).font(label(14.0)).color(color(BOX_TEXT)))
                .child(
                    row()
                        .gap(10.0)
                        .justify_end()
                        .child(button("Yes", c.yes, true))
                        .child(button("No", !c.yes, false)),
                ),
        )
}
