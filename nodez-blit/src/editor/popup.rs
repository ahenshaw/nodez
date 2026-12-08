//! The popups over the canvas: the add menu, a node's menu, a dropdown's
//! options and the color picker.

use blit::input::Key;
use blit::{Corners, KeyboardEvent};
use blit_gui_widget::text_input::{Edit, default_keymap};
use nodez::ecolor::Color32;
use nodez::emath::{Pos2, Rect, pos2, vec2};
use nodez::ui::lerp_color;
use nodez::{
    Align, Axis, EditorAction, Graph, LayoutOptions, NodeData, NodeLibrary, Spacing, TemplateId,
    Value, Widget,
};

use super::draw::{ACCENT, field_fill, popup_fill};
use super::ops::{field_spec, field_value, set_field};
use super::{EditTarget, Field, Frame, Interaction, Item, NodeEditor, Popup, Target};
use crate::paint::{Anchor, Canvas, PaintList};

const MENU_WIDTH: f32 = 260.0;
const SEARCH_HEIGHT: f32 = 28.0;
const ROW: f32 = 23.0;
const MENU_ROWS: usize = 16;
const FONT: f32 = 14.0;
const ITEM_WIDTH: f32 = 190.0;

/// The search box's keys: blit's, less the arrows, which move through the
/// list instead.
pub(super) fn search_keymap(event: KeyboardEvent<'_>, multiline: bool) -> Option<Edit> {
    match event {
        KeyboardEvent::Key(key) if matches!(key.key, Key::ArrowUp | Key::ArrowDown) => None,
        _ => default_keymap(event, multiline),
    }
}

/// One line of the add menu.
enum Row {
    Category(String, Color32),
    Entry(TemplateId),
}

impl NodeEditor {
    /// What the add menu lists for what has been typed so far.
    fn menu_rows(&self, library: &NodeLibrary, query: &str) -> Vec<Row> {
        let Some(Popup::AddMenu { link, .. }) = &self.state.popup else {
            return Vec::new();
        };
        let mut matches = library.search(query);
        if let Some(link) = link {
            matches.retain(|(_, template)| {
                if link.anchor_is_output {
                    template
                        .inputs
                        .iter()
                        .any(|s| !s.hidden && library.types.compatible(link.ty, s.ty))
                } else {
                    template
                        .outputs
                        .iter()
                        .any(|s| !s.hidden && library.types.compatible(s.ty, link.ty))
                }
            });
        }
        // Browsing, not searching: group by category, as Blender's menu does.
        if query.trim().is_empty() && link.is_none() && library.categories().nth(1).is_some() {
            let mut rows = Vec::new();
            for category in library.categories() {
                let inside: Vec<_> = matches
                    .iter()
                    .filter(|(_, t)| t.category == category)
                    .collect();
                if inside.is_empty() {
                    continue;
                }
                let color = library.category_color(category).unwrap_or(Color32::GRAY);
                rows.push(Row::Category(category.to_owned(), color));
                rows.extend(inside.into_iter().map(|(id, _)| Row::Entry(*id)));
            }
            rows
        } else {
            matches.into_iter().map(|(id, _)| Row::Entry(id)).collect()
        }
    }

    /// What has been typed into the add menu's search box.
    fn query(&self) -> &str {
        match &self.state.editing {
            Some(e) if e.target == EditTarget::Search => e.text.value(),
            _ => "",
        }
    }

    fn entries(&self, library: &NodeLibrary, query: &str) -> Vec<TemplateId> {
        self.menu_rows(library, query)
            .into_iter()
            .filter_map(|r| match r {
                Row::Entry(id) => Some(id),
                Row::Category(..) => None,
            })
            .collect()
    }

    /// Keep a popup of `size` anchored at `at` on screen.
    fn clamp(&self, at: Pos2, size: nodez::emath::Vec2) -> Rect {
        let x = at.x.min(self.size.x - size.x - 4.0).max(4.0);
        let y = at.y.min(self.size.y - size.y - 4.0).max(4.0);
        Rect::from_min_size(pos2(x, y), size)
    }

    pub(super) fn draw_popup<C: Canvas, N: NodeData>(
        &mut self,
        list: &mut PaintList,
        context: &mut C,
        library: &NodeLibrary,
        graph: &Graph<N>,
    ) {
        let Some(popup) = self.state.popup.clone() else {
            return;
        };
        match popup {
            Popup::AddMenu {
                at,
                link,
                highlighted,
                scroll,
                ..
            } => {
                self.draw_add_menu(
                    list,
                    context,
                    library,
                    at,
                    link.is_some(),
                    highlighted,
                    scroll,
                );
            }
            Popup::NodeMenu {
                at,
                align_open,
                group,
                ..
            } => self.draw_node_menu(list, context, at, align_open, group),
            Popup::Combo { field, rect } => {
                self.draw_combo(list, context, library, graph, field, rect)
            }
            Popup::Color { field, rect } => {
                self.draw_color(list, context, library, graph, field, rect)
            }
        }
    }

    fn panel(&mut self, list: &mut PaintList, rect: Rect) {
        list.rect(rect.translate(vec2(2.0, 4.0)), self.style.node_shadow, 6.0);
        list.rect_with(
            rect,
            popup_fill(&self.style),
            Some((1.0, self.style.node_outline)),
            Corners::all(5.0),
        );
        self.hits.push((rect, Target::Popup));
    }

    fn row_fill(&self, list: &mut PaintList, rect: Rect, highlighted: bool) {
        let hovered = self.state.pointer.is_some_and(|p| rect.contains(p));
        if highlighted {
            list.rect(rect, lerp_color(popup_fill(&self.style), ACCENT, 0.7), 3.0);
        } else if hovered {
            list.rect(
                rect,
                lerp_color(popup_fill(&self.style), Color32::WHITE, 0.08),
                3.0,
            );
        }
    }

    #[allow(clippy::too_many_arguments)] // each is a distinct part of the menu
    fn draw_add_menu<C: Canvas>(
        &mut self,
        list: &mut PaintList,
        context: &mut C,
        library: &NodeLibrary,
        at: Pos2,
        linked: bool,
        highlighted: usize,
        scroll: f32,
    ) {
        let rows = self.menu_rows(library, self.query());
        let count = rows.iter().filter(|r| matches!(r, Row::Entry(_))).count();
        let highlighted = highlighted.min(count.saturating_sub(1));
        let shown = rows.len().clamp(1, MENU_ROWS);
        let size = vec2(MENU_WIDTH, SEARCH_HEIGHT + 12.0 + shown as f32 * ROW);
        let rect = self.clamp(at, size);
        self.panel(list, rect);

        let text = self.style.body_text;
        let search = Rect::from_min_size(
            rect.min + vec2(6.0, 6.0),
            vec2(rect.width() - 12.0, SEARCH_HEIGHT - 4.0),
        );
        list.rect(search, field_fill(&self.style), 3.0);
        self.hits.push((search, Target::Search));
        self.edit_rect = Some(search);
        let typed = self
            .state
            .editing
            .as_ref()
            .is_some_and(|e| !e.text.value().is_empty());
        if !typed {
            let hint = if linked {
                "Search nodes that take the wire\u{2026}"
            } else {
                "Search\u{2026}"
            };
            let inner = search.shrink2(vec2(4.0, 0.0));
            list.text(
                context,
                inner,
                hint,
                FONT,
                lerp_color(text, field_fill(&self.style), 0.5),
                Anchor::Left,
            );
        }

        let list_top = search.bottom() + 6.0;
        let body = Rect::from_min_max(
            pos2(rect.left() + 4.0, list_top),
            pos2(rect.right() - 4.0, rect.bottom() - 2.0),
        );
        if rows.is_empty() {
            let r = Rect::from_min_size(body.min + vec2(8.0, 0.0), vec2(body.width() - 8.0, ROW));
            list.text(
                context,
                r,
                "Nothing matches",
                FONT,
                lerp_color(text, popup_fill(&self.style), 0.5),
                Anchor::Left,
            );
            return;
        }
        // Scroll so the highlighted entry stays in view, then by the wheel.
        let index_of_highlighted = {
            let mut seen = 0;
            rows.iter()
                .position(|r| {
                    let hit = matches!(r, Row::Entry(_)) && seen == highlighted;
                    if matches!(r, Row::Entry(_)) {
                        seen += 1;
                    }
                    hit
                })
                .unwrap_or(0)
        };
        let max_first = rows.len().saturating_sub(MENU_ROWS);
        let mut first = ((scroll / ROW).round() as usize).min(max_first);
        if index_of_highlighted < first {
            first = index_of_highlighted;
        } else if index_of_highlighted >= first + MENU_ROWS {
            first = index_of_highlighted + 1 - MENU_ROWS;
        }
        if let Some(Popup::AddMenu {
            scroll,
            highlighted: h,
            ..
        }) = &mut self.state.popup
        {
            *scroll = first as f32 * ROW;
            *h = highlighted;
        }

        let mut entry_index = rows[..first]
            .iter()
            .filter(|r| matches!(r, Row::Entry(_)))
            .count();
        for (i, row) in rows.iter().enumerate().skip(first).take(MENU_ROWS) {
            let r = Rect::from_min_size(
                pos2(body.left(), body.top() + (i - first) as f32 * ROW),
                vec2(body.width(), ROW),
            );
            match row {
                Row::Category(name, color) => {
                    let label = r.shrink2(vec2(6.0, 0.0));
                    list.text(context, label, name, FONT - 1.0, *color, Anchor::Left);
                }
                Row::Entry(id) => {
                    let Some(template) = library.get(*id) else {
                        continue;
                    };
                    self.row_fill(list, r, entry_index == highlighted);
                    let bar = Rect::from_min_size(r.min + vec2(3.0, 3.0), vec2(3.0, ROW - 6.0));
                    list.rect(bar, library.header_color(template), 1.0);
                    let label =
                        Rect::from_min_max(pos2(r.left() + 12.0, r.top()), r.max - vec2(6.0, 0.0));
                    list.text(context, label, &template.label, FONT, text, Anchor::Left);
                    if linked || typed {
                        let faint = lerp_color(text, popup_fill(&self.style), 0.45);
                        list.text(
                            context,
                            label,
                            &template.category,
                            FONT - 2.0,
                            faint,
                            Anchor::Right,
                        );
                    }
                    self.hits.push((r, Target::MenuEntry(*id)));
                    entry_index += 1;
                }
            }
        }
        if rows.len() > MENU_ROWS {
            // How far down the list the view is.
            let track = Rect::from_min_max(
                pos2(rect.right() - 4.0, body.top()),
                pos2(rect.right() - 2.0, body.bottom()),
            );
            let t0 = first as f32 / rows.len() as f32;
            let t1 = (first + MENU_ROWS) as f32 / rows.len() as f32;
            let thumb = Rect::from_min_max(
                pos2(track.left(), track.top() + track.height() * t0),
                pos2(track.right(), track.top() + track.height() * t1),
            );
            list.rect(thumb, lerp_color(popup_fill(&self.style), text, 0.35), 1.0);
        }
    }

    /// The node menu's entries, with whether each can be picked now.
    fn node_items(&self, group: bool) -> Vec<Option<(Item, String, bool)>> {
        let many = self.state.selection.len() > 1;
        let mut items = vec![
            Some((Item::Rename, "Rename\u{2026}".to_owned(), true)),
            Some((Item::Duplicate, "Duplicate".to_owned(), true)),
            Some((Item::Collapse, "Collapse / Expand".to_owned(), true)),
            Some((Item::Mute, "Mute / Unmute".to_owned(), true)),
            Some((Item::Align, "Align".to_owned(), many)),
            None,
        ];
        if group {
            items.insert(2, Some((Item::Ungroup, "Ungroup".to_owned(), true)));
        }
        items.extend([

            Some((Item::DisconnectAll, "Disconnect all".to_owned(), true)),
            Some((Item::Delete, "Delete".to_owned(), true)),
        ]);
        if !self.node_menu.is_empty() {
            items.push(None);
        }
        items.extend(
            self.node_menu
                .iter()
                .enumerate()
                .map(|(i, s)| Some((Item::Custom(i), s.clone(), true))),
        );
        items
    }

    fn align_items(&self) -> Vec<Option<(Item, String, bool)>> {
        let options = LayoutOptions::default();
        let three = self.state.selection.len() > 2;
        let item = |item, label: &str, enabled| Some((item, label.to_owned(), enabled));
        vec![
            item(Item::AlignTo(Align::Left), "Left", true),
            item(Item::AlignTo(Align::CenterX), "Center", true),
            item(Item::AlignTo(Align::Right), "Right", true),
            None,
            item(Item::AlignTo(Align::Top), "Top", true),
            item(Item::AlignTo(Align::CenterY), "Middle", true),
            item(Item::AlignTo(Align::Bottom), "Bottom", true),
            None,
            // Even spacing needs a node between the two it pins.
            item(
                Item::Distribute(Axis::X, Spacing::Even),
                "Space across",
                three,
            ),
            item(
                Item::Distribute(Axis::Y, Spacing::Even),
                "Space down",
                three,
            ),
            None,
            item(
                Item::Distribute(Axis::X, Spacing::Fixed(options.column_gap)),
                "Stack across",
                true,
            ),
            item(
                Item::Distribute(Axis::Y, Spacing::Fixed(options.row_gap)),
                "Stack down",
                true,
            ),
        ]
    }

    fn draw_items<C: Canvas>(
        &mut self,
        list: &mut PaintList,
        context: &mut C,
        at: Pos2,
        items: &[Option<(Item, String, bool)>],
        open: Option<Item>,
    ) -> Rect {
        let height: f32 = items
            .iter()
            .map(|i| if i.is_some() { ROW } else { 7.0 })
            .sum::<f32>()
            + 8.0;
        let rect = self.clamp(at, vec2(ITEM_WIDTH, height));
        self.panel(list, rect);
        let text = self.style.body_text;
        let mut y = rect.top() + 4.0;
        for item in items {
            let Some((item, label, enabled)) = item else {
                let line = Rect::from_min_size(
                    pos2(rect.left() + 6.0, y + 3.0),
                    vec2(rect.width() - 12.0, 1.0),
                );
                list.rect(line, lerp_color(popup_fill(&self.style), text, 0.15), 0.0);
                y += 7.0;
                continue;
            };
            let r = Rect::from_min_size(pos2(rect.left() + 4.0, y), vec2(rect.width() - 8.0, ROW));
            if *enabled {
                self.row_fill(list, r, open == Some(*item));
                self.hits.push((r, Target::Item(*item)));
            }
            let color = if *enabled {
                text
            } else {
                lerp_color(text, popup_fill(&self.style), 0.55)
            };
            let label_rect = r.shrink2(vec2(8.0, 0.0));
            list.text(context, label_rect, label, FONT, color, Anchor::Left);
            if *item == Item::Align {
                list.text(context, label_rect, "\u{25B8}", FONT, color, Anchor::Right);
            }
            y += ROW;
        }
        rect
    }

    fn draw_node_menu<C: Canvas>(
        &mut self,
        list: &mut PaintList,
        context: &mut C,
        at: Pos2,
        align_open: bool,
        group: bool,
    ) {
        let items = self.node_items(group);
        let open = align_open.then_some(Item::Align);
        let rect = self.draw_items(list, context, at, &items, open);
        if align_open {
            // Beside the Align entry.
            let index = items
                .iter()
                .position(|i| matches!(i, Some((Item::Align, ..))))
                .unwrap_or(0);
            let y = rect.top() + 4.0 + index as f32 * ROW - 4.0;
            let mut x = rect.right() - 2.0;
            if x + ITEM_WIDTH > self.size.x {
                x = rect.left() - ITEM_WIDTH + 2.0;
            }
            let align = self.align_items();
            self.draw_items(list, context, pos2(x, y), &align, None);
        }
    }

    fn draw_combo<C: Canvas, N: NodeData>(
        &mut self,
        list: &mut PaintList,
        context: &mut C,
        library: &NodeLibrary,
        graph: &Graph<N>,
        field: Field,
        under: Rect,
    ) {
        let (Some(spec), Some(value)) = (
            field_spec(graph, library, field.node, field.slot),
            field_value(graph, library, field),
        ) else {
            return;
        };
        let Widget::Combo { options } = spec.widget else {
            return;
        };
        let current = value.as_str().unwrap_or_default();
        // As big as the field it drops from, so it reads at any zoom.
        let row = under.height().max(ROW * 0.8);
        let font = (self.style.body_font_size * self.state.zoom).max(FONT * 0.8);
        let size = vec2(under.width().max(120.0), options.len() as f32 * row + 8.0);
        let rect = self.clamp(under.left_bottom() + vec2(0.0, 2.0), size);
        self.panel(list, rect);
        for (i, option) in options.iter().enumerate() {
            let r = Rect::from_min_size(
                pos2(rect.left() + 4.0, rect.top() + 4.0 + i as f32 * row),
                vec2(rect.width() - 8.0, row),
            );
            self.row_fill(list, r, option == current);
            list.text(
                context,
                r.shrink2(vec2(8.0, 0.0)),
                option,
                font,
                self.style.body_text,
                Anchor::Left,
            );
            self.hits.push((r, Target::ComboOption(i)));
        }
    }

    fn draw_color<C: Canvas, N: NodeData>(
        &mut self,
        list: &mut PaintList,
        context: &mut C,
        library: &NodeLibrary,
        graph: &Graph<N>,
        field: Field,
        under: Rect,
    ) {
        let (Some(spec), Some(value)) = (
            field_spec(graph, library, field.node, field.slot),
            field_value(graph, library, field),
        ) else {
            return;
        };
        let Widget::Color { alpha } = spec.widget else {
            return;
        };
        let rgba = value.as_color().unwrap_or([1.0; 4]);
        let channels = if *alpha { 4 } else { 3 };
        let size = vec2(220.0, 36.0 + channels as f32 * (ROW + 4.0) + 8.0);
        let rect = self.clamp(under.left_bottom() + vec2(0.0, 2.0), size);
        self.panel(list, rect);
        let to = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        let swatch =
            Rect::from_min_size(rect.min + vec2(8.0, 8.0), vec2(rect.width() - 16.0, 26.0));
        list.rect(
            swatch,
            Color32::from_rgba_unmultiplied(to(rgba[0]), to(rgba[1]), to(rgba[2]), to(rgba[3])),
            3.0,
        );
        list.outline(swatch, 1.0, self.style.node_outline, 3.0);
        let names = ["R", "G", "B", "A"];
        let tints = [
            Color32::from_rgb(0xD0, 0x50, 0x50),
            Color32::from_rgb(0x50, 0xB0, 0x50),
            Color32::from_rgb(0x50, 0x70, 0xD0),
            Color32::from_gray(0xA0),
        ];
        for channel in 0..channels {
            let top = swatch.bottom() + 6.0 + channel as f32 * (ROW + 4.0);
            let track =
                Rect::from_min_size(pos2(rect.left() + 8.0, top), vec2(rect.width() - 16.0, ROW));
            list.rect(track, field_fill(&self.style), 3.0);
            let t = rgba[channel].clamp(0.0, 1.0);
            if t > 0.0 {
                let filled = Rect::from_min_max(
                    track.min,
                    pos2(track.left() + track.width() * t, track.bottom()),
                );
                list.rect(filled, tints[channel], 3.0);
            }
            let inner = track.shrink2(vec2(6.0, 0.0));
            list.text(
                context,
                inner,
                names[channel],
                FONT,
                self.style.body_text,
                Anchor::Left,
            );
            list.text(
                context,
                inner,
                &to(rgba[channel]).to_string(),
                FONT,
                self.style.body_text,
                Anchor::Right,
            );
            self.hits.push((track, Target::ColorChannel(channel)));
        }
    }

    // ------------------------------------------------------------- picking

    pub(super) fn pick<N: NodeData>(
        &mut self,
        template: TemplateId,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        out: &mut Frame,
    ) {
        let Some(Popup::AddMenu {
            graph_pos, link, ..
        }) = self.state.popup.take()
        else {
            return;
        };
        self.state.editing = None;
        self.add_node(graph, library, template, graph_pos, link.as_ref(), out);
    }

    /// Enter in the search box: add what is highlighted for `query`.
    pub(super) fn pick_highlighted<N: NodeData>(
        &mut self,
        query: &str,
        graph: &mut Graph<N>,
        library: &NodeLibrary,
        out: &mut Frame,
    ) {
        let Some(Popup::AddMenu { highlighted, .. }) = &self.state.popup else {
            return;
        };
        let highlighted = *highlighted;
        let entries = self.entries(library, query);
        match entries.get(highlighted.min(entries.len().saturating_sub(1))) {
            Some(id) => self.pick(*id, graph, library, out),
            None => self.state.popup = None,
        }
    }

    pub(super) fn menu_item<N: NodeData>(
        &mut self,
        item: Item,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let Some(Popup::NodeMenu {
            node,
            at,
            align_open,
            group,
        }) = self.state.popup.clone()
        else {
            return;
        };
        if item == Item::Align {
            self.state.popup = Some(Popup::NodeMenu {
                node,
                at,
                align_open: !align_open,
                group,
            });
            return;
        }
        self.state.popup = None;
        match item {
            Item::Rename => {
                if let Some(n) = graph.node(node) {
                    self.state.editing = Some(super::Editing::new(
                        EditTarget::Rename(node),
                        &n.title,
                        false,
                        true,
                    ));
                }
            }
            Item::Duplicate => self.duplicate(graph, out),
            Item::Ungroup => self.ungroup(&[node], library, graph, out),
            Item::Collapse => {
                self.toggle_collapse(&std::collections::HashSet::from([node]), graph, out)
            }
            Item::Mute => self.toggle_mute(&std::collections::HashSet::from([node]), graph, out),
            Item::AlignTo(_) | Item::Distribute(..) => self.arrange(graph, library, item, out),
            Item::DisconnectAll => self.disconnect_node(node, graph, out),
            Item::Delete => self.delete_selected(graph, out),
            Item::Custom(i) => {
                if let Some(item) = self.node_menu.get(i) {
                    out.actions.push(EditorAction::NodeMenu {
                        node,
                        item: item.clone(),
                    });
                }
            }
            Item::Align => {}
        }
    }

    pub(super) fn pick_option<N: NodeData>(
        &mut self,
        index: usize,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let Some(Popup::Combo { field, .. }) = self.state.popup.take() else {
            return;
        };
        if let Some(Widget::Combo { options }) =
            field_spec(graph, library, field.node, field.slot).map(|s| s.widget.clone())
            && let Some(option) = options.get(index)
        {
            set_field(graph, library, field, Value::Choice(option.clone()), out);
        }
    }

    pub(super) fn press_color<N: NodeData>(
        &mut self,
        channel: usize,
        at: Pos2,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let Some(Popup::Color { field, .. }) = self.state.popup else {
            return;
        };
        let Some(track) = self
            .hits
            .iter()
            .find(|(_, t)| *t == Target::ColorChannel(channel))
            .map(|(r, _)| *r)
        else {
            return;
        };
        self.state.interaction = Interaction::ColorChannel {
            field,
            channel,
            track,
        };
        self.set_channel(field, channel, track, at, library, graph, out);
    }

    #[allow(clippy::too_many_arguments)] // each is a distinct part of the edit
    pub(super) fn set_channel<N: NodeData>(
        &mut self,
        field: Field,
        channel: usize,
        track: Rect,
        at: Pos2,
        library: &NodeLibrary,
        graph: &mut Graph<N>,
        out: &mut Frame,
    ) {
        let Some(value) = field_value(graph, library, field) else {
            return;
        };
        let mut rgba = value.as_color().unwrap_or([1.0; 4]);
        // Whole steps of 1/255, as the swatch shows.
        let t = ((at.x - track.left()) / track.width().max(1.0)).clamp(0.0, 1.0);
        rgba[channel.min(3)] = (t * 255.0).round() / 255.0;
        set_field(graph, library, field, Value::Color(rgba), out);
    }
}
