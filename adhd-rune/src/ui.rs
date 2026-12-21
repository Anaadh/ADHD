use super::*;
pub const CYAN: Rgb = [82, 246, 236];
pub const DIM: Rgb = [182, 166, 213];
pub const BAR: Rgb = [25, 19, 47];
pub const LIT: Rgb = [50, 36, 81];
pub fn label(t: impl Into<String>, rgb: Rgb) -> El {
    text(t.into())
        .font(TextStyle::new(13., 550.))
        .color(color(rgb))
        .truncate_fade()
}
pub fn btn(t: impl Into<String>, on: bool, f: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .center_y()
        .px(9.)
        .h(28.)
        .radius(6.)
        .fill(color(if on { LIT } else { BAR }))
        .hover(color([65, 46, 100]))
        .child(label(t, if on { CYAN } else { DIM }))
        .on_press(f)
}
fn tabs(s: &State) -> El {
    let mut bar = row()
        .w_full()
        .h(42.)
        .gap(4.)
        .px(10.)
        .center_y()
        .fill(color(BAR));
    let mut strip = row().grow(1.).min_w(0.).gap(4.).center_y();
    let count = ((s.width - if s.width > 700. { 340. } else { 90. }) / 100.).max(1.) as usize;
    let first = (s.active + 1).saturating_sub(count);
    for (i, t) in s.tabs.iter().enumerate().skip(first).take(count) {
        let on = i == s.active;
        strip = strip.child(
            row()
                .key(format!("tab{}", t.id))
                .h(32.)
                .w(188.)
                .shrink()
                .min_w(0.)
                .px(6.)
                .radius(6.)
                .gap(5.)
                .center_y()
                .fill(color(if on { LIT } else { BAR }))
                .hover(color([58, 43, 86]))
                .child(label(
                    format!(" {}", i + 1),
                    if on { s.fx.accent() } else { DIM },
                ))
                .child(
                    label(t.name(), if on { screen::FOREGROUND } else { DIM })
                        .grow(1.)
                        .min_w(0.),
                )
                .child(btn(
                    if t.unread { "●" } else { "×" },
                    t.unread,
                    move |s, tx| s.close(i, tx),
                ))
                .on_middle_press(move |s: &mut State, tx: &mut Tx| s.close(i, tx))
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    s.select(i);
                    tx.blur();
                    s.web.focus = false
                })
                .child(if on {
                    el().absolute(8., 30.)
                        .size(72., 2.)
                        .fill(color(s.fx.accent()).alpha(s.fx.light().min(1.)))
                } else {
                    el().absolute(0., 0.)
                }),
        );
    }
    bar = bar.child(strip.child(btn("+", false, |s, tx| {
        if let Err(e) = s.open(&json!({})) {
            s.notice(e)
        }
        tx.blur();
        s.web.focus = false
    })));
    if s.width > 700. {
        bar = bar.child(
            btn(
                if s.media.title.is_empty() {
                    "Spotify"
                } else {
                    &s.media.title
                },
                false,
                |s, _| {
                    s.music("open");
                },
            )
            .w(130.),
        );
        for (t, a) in [
            ("◀", "previous"),
            (if s.media.playing { "Ⅱ" } else { "▶" }, "toggle"),
            ("▶|", "next"),
            (if s.fx.beat > 0.5 { "●" } else { "♫" }, "sync"),
        ] {
            bar = bar.child(btn(t, a == "sync" && s.fx.cfg.sync, move |s, _| {
                s.music(a);
            }));
        }
    }
    bar
}
fn footer(s: &State) -> El {
    let mut bar = row()
        .w_full()
        .h(40.)
        .gap(3.)
        .px(8.)
        .center_y()
        .fill(color(BAR));
    for (i, (t, action)) in [
        ("Settings", "settings"),
        ("Notes", "notes"),
        ("YouTube", "youtube"),
        ("Browser", "browser"),
    ]
    .into_iter()
    .enumerate()
    {
        if s.width < 395. && i > 2 {
            break;
        }
        bar = bar.child(
            btn(
                t,
                match action {
                    "settings" => s.fx.panel,
                    "notes" => s.notes.open,
                    "youtube" => s.web.video(),
                    _ => s.web.mode == "browser",
                },
                move |s, tx| s.show(action, tx),
            )
            .key(action),
        );
    }
    let cfg = &s.fx.cfg;
    for (i, t) in [
        ["Soft", "Vivid", "Max"][cfg.level],
        ["Orbit", "Rain", "Signal"][cfg.scene],
        if cfg.visual { "FX on" } else { "FX off" },
        "Demo",
        if cfg.audio { "Sound" } else { "Muted" },
    ]
    .iter()
    .enumerate()
    {
        if s.width < 450. + i as f32 * 94. {
            break;
        }
        bar = bar.child(
            btn(
                format!("F{}  {t}", 6 + i),
                [false, false, cfg.visual, s.fx.demo, cfg.audio][i],
                move |s, _| s.fx.toggle(6 + i as u8),
            )
            .key(format!("fx{i}")),
        );
    }
    if s.width > 975. && cfg.visual && s.fps > 0. {
        bar = bar.child(el().grow(1.)).child(label(
            format!("{:.0} FPS   {:.1} ms", s.fps, 1000. / s.fps.max(1.)),
            DIM,
        ));
    }
    bar
}
pub fn terminal(s: &State) -> El {
    let (cw, ch, _) = s.cell();
    let mut area = el()
        .key("terminal")
        .grow(1.)
        .min_w(0.)
        .min_h(0.)
        .h_full()
        .on_layout_tx(|s: &mut State, [_, _, w, h], tx: &mut Tx| s.layout(w, h, tx.scale()))
        .on_drag(move |s: &mut State, d, tx| {
            tx.blur();
            s.web.focus = false;
            let pos = |x: f32, y: f32| {
                (x / cw).floor().clamp(0., s.size.cols as f32 - 1.) as usize
                    + (y / ch).floor().clamp(0., s.size.rows as f32 - 1.) as usize
                        * s.size.cols as usize
            };
            let a = pos(d.start_x, d.start_y);
            let b = pos(d.x, d.y);
            s.selection = (a != b).then_some((a.min(b), a.max(b)));
        })
        .on_wheel(|s: &mut State, e, _| {
            if e.dy != 0. {
                s.scroll(e.dy.signum() as i32 * if e.precise { 1 } else { 3 });
            }
            true
        })
        .on_secondary_press(|s: &mut State, _, tx| {
            if !s.copy(tx) {
                s.paste(tx)
            }
        });
    if let Some(msg) = &s.error {
        return area.child(label(msg, ACCENT));
    }
    let (dx, dy) = s.fx.shift();
    if s.fx.light() > 0. {
        area = area.child(
            grid(s.size.cols, cw, ch, s.rows.clone())
                .size(s.area.0, s.area.1)
                .absolute(dx, dy)
                .blur(4.)
                .opacity(0.22 * s.fx.light()),
        );
    }
    area = area.child(grid(s.size.cols, cw, ch, s.rows.clone()).absolute(dx, dy));
    if let Some((a, b)) = s.selection {
        let n = s.size.cols as usize;
        for y in a / n..=b / n {
            let start = a.saturating_sub(y * n);
            area = area.child(
                el().absolute(start as f32 * cw, y as f32 * ch)
                    .size(((b + 1 - y * n).min(n) - start) as f32 * cw, ch)
                    .fill(color(CYAN).alpha(0.24)),
            );
        }
    }
    s.fx.draw(s, area)
}
pub fn root(s: &State) -> El {
    let mut body = row().w_full().grow(1.).min_h(0.).padding(PAD).gap(14.);
    if s.fx.cfg.visual {
        body = body.child(s.fx.sky(s.width, (s.height - 82.).max(0.)));
    }
    body = body.child(terminal(s));
    if s.notes.open {
        body = body.child(s.notes.view(s.width));
    }
    if !s.web.mode.is_empty() {
        body = body.child(s.web.view(s));
    }
    let mut app = col()
        .w_full()
        .h_full()
        .fill(color(BACKGROUND))
        .on_layout_tx(|s: &mut State, [_, _, w, h], _| {
            s.width = w;
            s.height = h;
        })
        .child(tabs(s))
        .child(body)
        .child(footer(s));
    if s.fx.panel {
        app = app.child(s.fx.settings(s.width, s.height));
    }
    if let Some((msg, _)) = &s.banner {
        app = app.child(
            row()
                .absolute(20., s.height - 98.)
                .padding(12.)
                .radius(8.)
                .fill(color(LIT))
                .child(label(msg, CYAN)),
        );
    }
    if let Some(splash) = s.fx.splash(s) {
        app = app.child(splash);
    }
    app
}
