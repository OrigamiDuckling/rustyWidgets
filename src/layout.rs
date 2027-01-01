//! One selected layout at a time. No desktop capture and no preview HWNDs.
use crate::{
    graphics::Surface, monitor::Data, native::monitor_rects, runtime::*, settings::Placement,
};
use std::collections::VecDeque;
use windows::Win32::Foundation::RECT;

#[derive(Default)]
pub struct Preview {
    pub pending: VecDeque<Placement>,
    screens: Vec<RECT>,
    scenes: Vec<(Placement, Scene, f32)>,
    missing: usize,
}
impl Preview {
    pub fn start(&mut self, entries: &[Placement]) {
        self.screens = monitor_rects();
        self.pending.extend(entries.iter().take(100).cloned());
        self.missing = entries.len().saturating_sub(100);
    }
    pub fn add(&mut self, p: Placement, active: Option<(&Scene, f32)>, data: &Data) {
        let (scene, dpi) = if let Some((scene, dpi)) = active {
            (scene.clone(), dpi)
        } else {
            let Ok(mut skin) = Skin::open(p.item.clone()) else {
                self.missing += 1;
                return;
            };
            // Layout selection must not execute a saved script.
            if skin.ini.sections.iter().any(|(_, m)| {
                m.get("measure")
                    .is_some_and(|s| s.eq_ignore_ascii_case("script"))
            }) {
                self.missing += 1;
                return;
            }
            (skin.render(data, &p.style), 1.)
        };
        if scene.ops.is_empty() {
            self.missing += 1;
            return;
        }
        self.scenes.push((p, scene, dpi));
    }
    pub fn paint(
        &self,
        surf: &mut Surface,
        [x, y, w, h]: Rect,
        dpi: f32,
    ) -> windows::core::Result<()> {
        let Some(first) = self.screens.first() else {
            return Ok(());
        };
        let mut bounds = *first;
        for r in &self.screens {
            bounds.left = bounds.left.min(r.left);
            bounds.top = bounds.top.min(r.top);
            bounds.right = bounds.right.max(r.right);
            bounds.bottom = bounds.bottom.max(r.bottom);
        }
        let dw = (bounds.right - bounds.left).max(1) as f32;
        let dh = (bounds.bottom - bounds.top).max(1) as f32;
        let factor = (w / dw).min(h / dh);
        let ox = x + (w - dw * factor) / 2. - bounds.left as f32 * factor;
        let oy = y + (h - dh * factor) / 2. - bounds.top as f32 * factor;
        for r in &self.screens {
            let rect = [
                ox + r.left as f32 * factor,
                oy + r.top as f32 * factor,
                (r.right - r.left) as f32 * factor,
                (r.bottom - r.top) as f32 * factor,
            ];
            surf.paint(
                &[
                    Draw(rect, 0x34383eff, Ink::Box(3.)),
                    Draw(rect, 0x8994a080, Ink::Outline(3., 1.)),
                ],
                dpi,
                0.,
                0.,
                1.,
            )?;
        }
        for (p, scene, scale) in &self.scenes {
            let [px, py] = p.pos;
            let Some(r) = self
                .screens
                .iter()
                .find(|r| px >= r.left && px < r.right && py >= r.top && py < r.bottom)
            else {
                continue;
            };
            let clip = [
                ox + r.left as f32 * factor,
                oy + r.top as f32 * factor,
                (r.right - r.left) as f32 * factor,
                (r.bottom - r.top) as f32 * factor,
            ];
            surf.preview(
                clip.map(|v| v * dpi),
                &scene.ops,
                dpi * factor * p.style.zoom * scale,
                (ox + px as f32 * factor) * dpi,
                (oy + py as f32 * factor) * dpi,
                p.style.opacity,
            )?;
        }
        let unavailable = self.missing
            + self
                .scenes
                .iter()
                .filter(|(p, _, _)| {
                    !self.screens.iter().any(|r| {
                        p.pos[0] >= r.left
                            && p.pos[0] < r.right
                            && p.pos[1] >= r.top
                            && p.pos[1] < r.bottom
                    })
                })
                .count();
        if unavailable > 0 {
            surf.paint(
                &[Draw(
                    [x, y + h - 20., w, 20.],
                    0xffdeaaff,
                    Ink::Text(
                        format!("{unavailable} unavailable in preview"),
                        "Segoe UI".into(),
                        12.,
                        49,
                        None,
                    ),
                )],
                dpi,
                0.,
                0.,
                1.,
            )?;
        }
        Ok(())
    }
}
