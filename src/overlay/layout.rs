//! Legacy marker text alignment with a deterministic two-pass overlap check.

use crate::markers::Align;

#[derive(Clone, Copy)]
struct Box2 {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl Box2 {
    fn overlap(self, other: Self) -> i64 {
        let w = self.right.min(other.right) - self.left.max(other.left);
        let h = self.bottom.min(other.bottom) - self.top.max(other.top);
        w.max(0).saturating_mul(h.max(0))
    }
}

/// The dimensions and anchor for one marker label.
#[derive(Clone, Copy)]
pub struct Placement {
    /// Pixel position of the marker.
    pub center: (i32, i32),
    /// Width and height of the glyph box.
    pub text: (i64, i64),
    /// Full symbol or icon width and height.
    pub icon: (i64, i64),
    /// Configured alignment; automatic labels may be repositioned.
    pub requested: Align,
    /// Current alignment, initialized from the requested one.
    pub chosen: Align,
}

impl Placement {
    /// Starts at the fixed alignment, or right of an automatic marker.
    pub fn new(center: (i32, i32), text: (i64, i64), icon: (i64, i64), align: Align) -> Self {
        Self {
            center,
            text,
            icon,
            requested: align,
            chosen: if align == Align::Auto {
                Align::Right
            } else {
                align
            },
        }
    }

    fn text_box(self) -> Box2 {
        let (x, y) = (i64::from(self.center.0), i64::from(self.center.1));
        let (dx, dy) = self.chosen.offset(self.text, self.icon);
        let left = x + dx - 1;
        let top = y + dy - self.text.1 / 2 - 1;
        Box2 {
            left,
            top,
            right: left + self.text.0 + 1,
            bottom: top + self.text.1 + 1,
        }
    }

    fn icon_box(self) -> Box2 {
        let left = i64::from(self.center.0) - self.icon.0 / 2;
        let top = i64::from(self.center.1) - self.icon.1 / 2;
        Box2 {
            left,
            top,
            right: left + self.icon.0,
            bottom: top + self.icon.1,
        }
    }

    fn overhang(self, area: (u32, u32)) -> i64 {
        let b = self.text_box();
        let vert = (0_i64.max(-b.top)).max(b.bottom - i64::from(area.1));
        let hor = (0_i64.max(-b.left)).max(b.right - i64::from(area.0));
        vert.saturating_mul(self.text.0)
            .saturating_add(hor.saturating_mul(self.text.1))
    }
}

/// Arrange automatic labels in x order, optimizing overlap twice. Fixed
/// alignments still contribute to overlap and never move. Entry order breaks
/// ties, matching draw order for markers at the same screen x.
pub fn arrange(area: (u32, u32), markers: &mut [Option<Placement>]) -> Option<()> {
    let mut order: Vec<_> = markers
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.map(|p| (p.center.0, i)))
        .collect();
    order.sort();
    let auto = order
        .iter()
        .filter(|(_, i)| markers[*i].is_some_and(|p| p.requested == Align::Auto))
        .count();
    if auto != 0 && auto.saturating_mul(order.len()) > 8_000_000 {
        return None;
    }
    for _ in 0..2 {
        for &(_, i) in &order {
            let mut candidate = markers[i]?;
            if candidate.requested != Align::Auto {
                continue;
            }
            let mut best = (i64::MAX, Align::Right);
            for align in [Align::Right, Align::Left, Align::Above, Align::Below] {
                candidate.chosen = align;
                let text = candidate.text_box();
                let mut score = candidate.overhang(area);
                for &(_, j) in &order {
                    if i != j {
                        let other = markers[j]?;
                        score = score
                            .saturating_add(text.overlap(other.text_box()))
                            .saturating_add(text.overlap(other.icon_box()));
                    }
                }
                if score < best.0 {
                    best = (score, align);
                }
                if score == 0 {
                    break;
                }
            }
            candidate.chosen = best.1;
            markers[i] = Some(candidate);
        }
    }
    Some(())
}
