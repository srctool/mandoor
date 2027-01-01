use super::*;
fn dot(window: &mut Window, p: Point<Pixels>, r: f32, color: Hsla, hollow: bool) {
    let radius = px(r);
    let bounds = Bounds::new(
        point(p.x - radius, p.y - radius),
        size(radius * 2., radius * 2.),
    );
    let q = fill(bounds, if hollow { color.opacity(0.05) } else { color }).corner_radii(radius);
    window.paint_quad(if hollow {
        q.border_widths(px(1.6)).border_color(color)
    } else {
        q
    });
}
pub(super) fn draw_links(edges: Vec<Edge>, expanded: bool, motion: Motion) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            for edge in edges {
                let at = |p: Position| {
                    point(
                        bounds.left() + bounds.size.width * column(p.column, expanded),
                        bounds.top() + px(p.y),
                    )
                };
                let mut a = at(edge.from);
                let mut b = at(edge.to);
                a.x += px(node_width(edge.from.column) / 2.);
                b.x -= px(node_width(edge.to.column) / 2.);
                let mid = (b.x + a.x) * 0.5;
                let pos = |t: f32| {
                    let u = 1. - t;
                    point(
                        a.x * (u * u * u) + mid * (3. * u * t) + b.x * (t * t * t),
                        a.y + (b.y - a.y) * (t * t * (3. - 2. * t)),
                    )
                };
                let color = edge
                    .status
                    .map_or(cx.theme().muted_foreground, |s| tone(s, cx));
                let mut path =
                    PathBuilder::stroke(px(if edge.status.is_some() { 1.8 } else { 1.1 }));
                if edge.idle {
                    for i in 0..20 {
                        path.move_to(pos(i as f32 / 20.));
                        path.line_to(pos((i as f32 + 0.52) / 20.));
                    }
                } else {
                    path.move_to(a);
                    path.cubic_bezier_to(b, point(mid, a.y), point(mid, b.y));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(
                        path,
                        color.opacity(if edge.dim {
                            0.15
                        } else if edge.status.is_some() {
                            0.82
                        } else {
                            0.48
                        }),
                    );
                }
                if edge.dim {
                    continue;
                }
                if edge.status == Some(Status::Running)
                    && let Some(t) = motion.running
                {
                    dot(window, pos(t), 4., color, false);
                }
            }
        },
    )
    .absolute()
    .size_full()
}

// One clock per frame. The icon on every link remains visible without animation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Motion {
    running: Option<f32>,
    lift: f32,
    failure: Option<f32>,
    ripples: [Option<f32>; 2],
}

impl Motion {
    pub(super) fn frame(
        ms: u64,
        visible: bool,
        connected: bool,
        paused: bool,
        reduced: bool,
    ) -> Self {
        if !visible || !connected || paused || reduced {
            return Self::default();
        }
        let phase = |period| (ms % period) as f32 / period as f32;
        let ripple = |delay| {
            let t = (phase(3600) - delay) / 0.43;
            (0.0..1.0).contains(&t).then_some(t)
        };
        Self {
            running: Some(phase(2250)),
            lift: 3. * (phase(2000) * std::f32::consts::TAU).sin(),
            failure: Some(phase(2800)),
            ripples: [ripple(0.), ripple(0.19)],
        }
    }
}

pub(super) fn counts(state: &State, ids: &[Id]) -> Vec<(Status, usize)> {
    let mut counts = Vec::new();
    for id in ids {
        let status = state.display_status(&state.workers[id]);
        if let Some((_, count)) = counts.iter_mut().find(|(s, _)| *s == status) {
            *count += 1;
        } else {
            counts.push((status, 1));
        }
    }
    counts
}

pub(super) struct Link<'a> {
    pub key: &'a Key,
    pub project: Id,
    pub instance: Option<Id>,
    pub customized: bool,
    pub expanded: bool,
}

fn curve_point(edge: &Edge, t: f32) -> (f32, f32) {
    let f = t * t * t + 1.5 * t * (1. - t);
    let y = edge.from.y + (edge.to.y - edge.from.y) * t * t * (3. - 2. * t);
    (f, y)
}

// At crossings, slide a badge along its curve before allowing an overlap.
// Test at the minimum graph width so zooming in cannot reduce the spacing.
pub(super) fn marker_position(
    edge: &Edge,
    index: usize,
    count: usize,
    occupied: &mut Vec<(f32, f32)>,
) -> f32 {
    let span = (column(3, false) - column(1, false)) * MIN_NETWORK_WIDTH - node_width(1);
    let preferred = (index as f32 + 0.5) / count as f32;
    let position = |t| {
        let (f, y) = curve_point(edge, t);
        (span * f, y)
    };
    let t = [preferred, 0.15, 0.85, 0.32, 0.68]
        .into_iter()
        .find(|&t| {
            let (x, y) = position(t);
            occupied
                .iter()
                .all(|(a, b)| (x - a).abs() >= 35. || (y - b).abs() >= 23.)
        })
        .unwrap_or(preferred);
    occupied.push(position(t));
    t
}

// Interpolate the same cubic as the canvas, keeping fixed-width tile offsets
// separate from the percentage coordinates used when the viewport resizes.
pub(super) fn marker(
    link: Link<'_>,
    edge: &Edge,
    t: f32,
    count: usize,
    motion: Motion,
    cx: &Ctx,
) -> Div {
    let k = link.key.clone();
    let pid = link.project;
    let status = edge.status;
    let color = status.map_or(cx.theme().muted_foreground, |s| tone(s, cx));
    let a = column(edge.from.column, link.expanded);
    let b = column(edge.to.column, link.expanded);
    let (f, y) = curve_point(edge, t);
    let x = a + (b - a) * f;
    let dx = node_width(edge.from.column) / 2.;
    let offset = dx - (dx + 66.) * f;
    let width = if status.is_none() {
        if link.customized { 18. } else { 10. }
    } else if link.instance.is_some() {
        21.
    } else {
        34.
    };
    let label = status.map_or("Idle link", Status::label);
    let id = format!("edge-{:?}-{pid}-{:?}-{status:?}", k, link.instance);
    let mut badge = control(id, format!("{label} · inspect connection"), cx)
        .ml(px(offset - width / 2.))
        .w(px(width))
        .h(px(if status.is_none() { width } else { 21. }))
        .gap_0p5()
        .rounded_full()
        .border_1()
        .border_color(color.opacity(0.66))
        .text_color(color)
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .bg(cx.theme().background)
        .hover(move |s| s.border_color(color).bg(color.opacity(0.14)))
        .on_click(cx.listener(move |v, _, _, cx| {
            v.graph.focus = Some(pid);
            v.graph.inspect = Some((k.clone(), pid));
            cx.notify();
        }));
    if let Some(s) = status {
        let rings = match s {
            Status::WaitingApproval => motion.ripples,
            Status::Failed => [motion.failure, None],
            _ => [None; 2],
        };
        if rings.iter().any(Option::is_some) {
            badge = badge.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        for phase in rings.into_iter().flatten() {
                            dot(
                                w,
                                bounds.center(),
                                10. + 10. * phase,
                                color.opacity((1. - phase) * 0.8),
                                true,
                            );
                        }
                    },
                )
                .absolute()
                .size_full(),
            );
        }
        badge = match s {
            Status::Running => badge.child(Icon::Activity),
            Status::WaitingApproval => badge.child(Icon::ShieldCheck),
            Status::Failed => badge.child(Icon::CircleX),
            Status::WaitingInput => badge.child(div().relative().top(px(motion.lift)).child("?")),
            Status::Queued => badge.child(Icon::Clock),
            _ => badge.child("·"),
        };
        if link.instance.is_none() {
            badge = badge.child(count.to_string());
        }
    } else if link.customized {
        badge = badge.child(Icon::Pencil);
    }
    div()
        .absolute()
        .left(relative(x))
        .top(px(y - if status.is_none() { width / 2. } else { 10.5 }))
        .child(badge)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn crossing_links_keep_separate_click_targets() {
        let mut occupied = Vec::new();
        for (start, end) in [(30., 90.), (90., 30.), (60., 60.)] {
            let edge = Edge {
                from: Position {
                    column: 1,
                    y: start,
                },
                to: Position { column: 3, y: end },
                status: Some(Status::Running),
                idle: false,
                dim: false,
            };
            marker_position(&edge, 0, 1, &mut occupied);
        }
        for (i, (x, y)) in occupied.iter().enumerate() {
            for (a, b) in &occupied[..i] {
                assert!((x - a).abs() >= 34. || (y - b).abs() >= 21.);
            }
        }
    }

    #[::core::prelude::v1::test]
    fn timing_and_motion_gates() {
        let frame = |t| Motion::frame(t, true, true, false, false);
        assert!(frame(200).running < frame(900).running);
        assert!(frame(500).lift > 0. && frame(1500).lift < 0.);
        assert!(frame(500).failure < frame(2000).failure);
        assert!(frame(100).ripples[0].is_some() && frame(100).ripples[1].is_none());
        assert!(frame(900).ripples.iter().all(Option::is_some));
        assert_eq!(frame(3000).ripples, [None, None]);
        for (visible, online, paused, reduced) in [
            (false, true, false, false),
            (true, false, false, false),
            (true, true, true, false),
            (true, true, false, true),
        ] {
            assert_eq!(
                Motion::frame(700, visible, online, paused, reduced),
                Motion::default()
            );
        }
    }
}
