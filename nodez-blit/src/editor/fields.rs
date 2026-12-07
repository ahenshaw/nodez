//! A node's editable values: drawn by the editor, edited by its own input
//! handling, with blit's text input over a field being typed into.

use nodez::ecolor::Color32;
use nodez::emath::{Rect, pos2, vec2};
use nodez::ui::lerp_color;
use nodez::{Graph, NodeData, NodeId, NodeLibrary, Value, Widget};

use super::draw::{ACCENT, field_fill};
use super::ops::{field_spec, field_value, number_text};
use super::{Field, NodeEditor, Slot, Target};
use crate::paint::{Anchor, Canvas, PaintList};

impl NodeEditor {
    /// One row's value: its label, and a field that edits it.
    #[allow(clippy::too_many_arguments)] // each is a distinct input to the row
    pub(super) fn draw_field<C: Canvas, N: NodeData>(
        &mut self,
        list: &mut PaintList,
        context: &mut C,
        library: &NodeLibrary,
        graph: &Graph<N>,
        row: Rect,
        node: NodeId,
        slot: Slot,
    ) {
        let (Some(spec), Some(value)) = (
            field_spec(graph, library, node, slot),
            field_value(
                graph,
                library,
                Field {
                    node,
                    slot,
                    part: 0,
                },
            ),
        ) else {
            return;
        };
        let style = self.style.clone();
        let zoom = self.state.zoom;
        let font = (style.body_font_size * zoom).max(4.0);
        let text = style.body_text;
        let fill = field_fill(&style);
        let pad = 4.0 * zoom;
        let corner = 3.0 * zoom;
        let field = Field {
            node,
            slot,
            part: 0,
        };
        let pointer = self.state.pointer.filter(|_| self.state.popup.is_none());
        let hot = move |rect: Rect| pointer.is_some_and(|p| rect.contains(p));
        let shade = |rect: Rect| {
            if hot(rect) {
                lerp_color(fill, Color32::WHITE, 0.08)
            } else {
                fill
            }
        };

        match spec.widget {
            Widget::None => {}

            Widget::Checkbox => {
                let side = (row.height() * 0.7).min(14.0 * zoom);
                let check = Rect::from_min_size(
                    pos2(row.left(), row.center().y - side * 0.5),
                    vec2(side, side),
                );
                let on = value.as_bool().unwrap_or(false);
                list.rect(check, if on { ACCENT } else { shade(row) }, corner);
                if on {
                    let s = side;
                    let o = check.min;
                    let tick = [pos2(0.22, 0.52), pos2(0.42, 0.72), pos2(0.78, 0.30)]
                        .map(|p| o + vec2(p.x * s, p.y * s));
                    stroke(list, &tick, (1.6 * zoom).max(1.0), Color32::WHITE);
                }
                let label = Rect::from_min_max(pos2(check.right() + pad, row.top()), row.max);
                list.text(context, label, spec.label, font, text, Anchor::Left);
                self.hits.push((row, Target::Field(field)));
            }

            Widget::Int { suffix, .. } | Widget::Float { suffix, .. } => {
                // Blender's number field: the label inside on the left, the
                // number on the right, arrows at the ends.
                list.rect(row, shade(row), corner);
                self.number_field(
                    list,
                    context,
                    row,
                    field,
                    spec.show_label.then_some(spec.label),
                    spec.widget,
                    &value,
                    suffix,
                    font,
                    text,
                );
                self.hits.push((row, Target::Field(field)));
            }

            Widget::Slider { min, max } => {
                list.rect(row, shade(row), corner);
                let x = value.as_f64().unwrap_or(*min);
                let t = if max > min {
                    ((x - min) / (max - min)).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                if !self.editing_field(field) && t > 0.0 {
                    let filled = Rect::from_min_max(
                        row.min,
                        pos2(row.left() + row.width() * t, row.bottom()),
                    );
                    let corners = if t >= 0.999 {
                        blit::Corners::all(corner)
                    } else {
                        blit::Corners::new().top_left(corner).bottom_left(corner)
                    };
                    list.rect_with(filled, ACCENT, None, corners);
                }
                self.number_field(
                    list,
                    context,
                    row,
                    field,
                    spec.show_label.then_some(spec.label),
                    spec.widget,
                    &value,
                    "",
                    font,
                    text,
                );
                self.hits.push((row, Target::Field(field)));
            }

            Widget::Text { hint, multiline } => {
                let rect = self.labelled(
                    list,
                    context,
                    row,
                    spec.label,
                    spec.show_label && !*multiline,
                    font,
                );
                list.rect(rect, shade(rect), corner);
                if self.editing_field(field) {
                    self.edit_rect = Some(rect);
                } else {
                    let inner = rect.shrink2(vec2(pad, 0.0));
                    match value.as_str().unwrap_or_default() {
                        "" => {
                            let hint = if hint.is_empty() {
                                spec.label
                            } else {
                                hint.as_str()
                            };
                            list.text(
                                context,
                                inner,
                                hint,
                                font,
                                lerp_color(text, fill, 0.5),
                                Anchor::Left,
                            );
                        }
                        s if *multiline => {
                            let line = font * 1.3;
                            for (i, l) in s.lines().enumerate() {
                                let top = rect.top() + 2.0 * zoom + i as f32 * line;
                                if top + line > rect.bottom() + 0.5 {
                                    break;
                                }
                                let r = Rect::from_min_size(
                                    pos2(inner.left(), top),
                                    vec2(inner.width(), line),
                                );
                                list.text(context, r, l, font, text, Anchor::Left);
                            }
                        }
                        s => list.text(context, inner, s, font, text, Anchor::Left),
                    }
                }
                self.hits.push((rect, Target::Field(field)));
            }

            Widget::Combo { options } => {
                let rect = self.labelled(list, context, row, spec.label, spec.show_label, font);
                list.rect(rect, shade(rect), corner);
                let current = value
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| options.first().cloned())
                    .unwrap_or_default();
                let arrow = rect.height() * 0.18;
                let inner = Rect::from_min_max(
                    pos2(rect.left() + pad, rect.top()),
                    pos2(rect.right() - pad * 2.0 - arrow * 2.0, rect.bottom()),
                );
                list.text(context, inner, &current, font, text, Anchor::Left);
                let c = pos2(rect.right() - pad - arrow, rect.center().y);
                list.polygon(
                    vec![
                        pos2(c.x - arrow, c.y - arrow * 0.5),
                        pos2(c.x + arrow, c.y - arrow * 0.5),
                        pos2(c.x, c.y + arrow * 0.6),
                    ],
                    text,
                );
                self.hits.push((rect, Target::Field(field)));
            }

            Widget::Color { .. } => {
                let rect = self.labelled(list, context, row, spec.label, spec.show_label, font);
                let [r, g, b, a] = value.as_color().unwrap_or([1.0; 4]);
                let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                if a < 1.0 {
                    // A checkerboard behind a see-through color.
                    list.rect(rect, Color32::from_gray(0xCC), corner);
                    let half = Rect::from_min_max(rect.center_top(), rect.right_bottom());
                    list.rect(half, Color32::from_gray(0x66), 0.0);
                }
                list.rect(
                    rect,
                    Color32::from_rgba_unmultiplied(to(r), to(g), to(b), to(a)),
                    corner,
                );
                list.outline(rect, 1.0, style.node_outline, corner);
                self.hits.push((rect, Target::Field(field)));
            }

            Widget::Vec2 { .. } | Widget::Vec3 { .. } => {
                let count = if matches!(spec.widget, Widget::Vec2 { .. }) {
                    2
                } else {
                    3
                };
                let row_height = style.row_height * zoom;
                let spacing = style.row_spacing * zoom;
                for (part, axis) in ["X", "Y", "Z"].into_iter().enumerate().take(count) {
                    let top = row.top() + (row_height + spacing) * part as f32;
                    let rect = Rect::from_min_max(
                        pos2(row.left(), top),
                        pos2(row.right(), top + row_height),
                    );
                    let field = Field { node, slot, part };
                    list.rect(rect, shade(rect), corner);
                    self.number_field(
                        list,
                        context,
                        rect,
                        field,
                        Some(axis),
                        spec.widget,
                        &value,
                        "",
                        font,
                        text,
                    );
                    self.hits.push((rect, Target::Field(field)));
                }
            }
        }
    }

    /// The label and number inside a number field, or the place to type one.
    #[allow(clippy::too_many_arguments)] // each is a distinct visual input
    fn number_field<C: Canvas>(
        &mut self,
        list: &mut PaintList,
        context: &mut C,
        rect: Rect,
        field: Field,
        label: Option<&str>,
        widget: &Widget,
        value: &Value,
        suffix: &str,
        font: f32,
        color: Color32,
    ) {
        if self.editing_field(field) {
            self.edit_rect = Some(rect);
            return;
        }
        let pad = 6.0 * self.state.zoom;
        let inner = rect.shrink2(vec2(pad, 0.0));
        let shown = format!("{}{suffix}", number_text(widget, value, field.part));
        match label {
            Some(label) => {
                list.text(context, inner, label, font, color, Anchor::Left);
                list.text(context, inner, &shown, font, color, Anchor::Right);
            }
            None => list.text(context, inner, &shown, font, color, Anchor::Center),
        }
    }

    /// Draw a label on the left of the row when asked to, and return the
    /// part of the row left for the field.
    fn labelled<C: Canvas>(
        &self,
        list: &mut PaintList,
        context: &mut C,
        row: Rect,
        label: &str,
        show: bool,
        font: f32,
    ) -> Rect {
        if !show {
            return row;
        }
        let zoom = self.state.zoom;
        let width = (row.width() * 0.4).min(90.0 * zoom);
        let label_rect = Rect::from_min_size(row.min, vec2(width, row.height()));
        list.text(
            context,
            label_rect,
            label,
            font,
            self.style.body_text,
            Anchor::Left,
        );
        Rect::from_min_max(pos2(row.left() + width + 2.0 * zoom, row.top()), row.max)
    }
}

/// A polyline `width` wide, as quads.
pub(super) fn stroke(
    list: &mut PaintList,
    points: &[nodez::emath::Pos2],
    width: f32,
    color: Color32,
) {
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let d = b - a;
        if d.length() < 0.01 {
            continue;
        }
        let n = d.normalized().rot90() * (width * 0.5);
        let e = d.normalized() * (width * 0.5);
        list.polygon(vec![a - n - e, b - n + e, b + n + e, a + n - e], color);
    }
}
