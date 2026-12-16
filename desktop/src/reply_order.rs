//! Local ordering of the replies already loaded in one conversation.
use super::*;
use std::cmp::Reverse;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Order {
    #[default]
    Relevant,
    Recent,
    Liked,
}

impl Order {
    fn label(self) -> &'static str {
        match self {
            Self::Relevant => "Most relevant",
            Self::Recent => "Most recent",
            Self::Liked => "Most liked",
        }
    }

    /// Rank branches by their first reply. Keep X's order for ties and
    /// within each branch, placing a verified parent before its children.
    pub(super) fn apply(self, posts: &mut [&Post], focal: &str) {
        if self == Self::Relevant || posts.len() < 3 || focal.is_empty() || posts[0].id != focal {
            return;
        }
        let replies = &mut posts[1..];
        if replies.iter().any(|p| p.id == focal) {
            return;
        }

        // Most snapshots only have direct replies. Skip building a tree
        // when none of the loaded posts can be a parent.
        if replies
            .iter()
            .all(|p| p.reply_to.as_deref().is_none_or(|id| id == focal))
        {
            match self {
                Self::Recent => replies.sort_by_key(|p| Reverse(p.created_at)),
                Self::Liked => replies.sort_by_key(|p| Reverse(p.likes)),
                Self::Relevant => {}
            }
            return;
        }

        let mut by_id = HashMap::with_capacity(replies.len());
        for (i, reply) in replies.iter().enumerate() {
            if reader::real(reply) && reply.id.len() <= 20 && !reply.id.starts_with('0') {
                // A duplicate is ambiguous even if both cards look alike.
                by_id
                    .entry(reply.id.as_str())
                    .and_modify(|v| *v = None)
                    .or_insert(Some(i));
            }
        }
        let mut children = vec![Vec::new(); replies.len()];
        let mut roots = Vec::new();
        for (i, reply) in replies.iter().enumerate() {
            // A reply must have a later status ID than its parent. This
            // also breaks self-links and cycles without any recursion.
            let parent =
                conversation::parent_id(reply).and_then(|id| by_id.get(id).copied().flatten());
            if let Some(parent) = parent
                && by_id.get(reply.id.as_str()) == Some(&Some(i))
            {
                children[parent].push(i);
            } else {
                roots.push(i);
            }
        }
        match self {
            Self::Recent => roots.sort_by_key(|&i| Reverse(replies[i].created_at)),
            Self::Liked => roots.sort_by_key(|&i| Reverse(replies[i].likes)),
            Self::Relevant => return,
        }

        // Each child belongs to at most one branch, visited iteratively
        // so even a long chain does not consume the call stack.
        let mut ordered = Vec::with_capacity(replies.len());
        roots.reverse();
        while let Some(i) = roots.pop() {
            ordered.push(replies[i]);
            roots.extend(children[i].iter().rev());
        }
        if ordered.len() == replies.len() {
            replies.copy_from_slice(&ordered);
        }
    }
}

pub(super) fn picker(ui: &mut Ui, order: &mut Order) -> bool {
    const OPTIONS: [Order; 3] = [Order::Relevant, Order::Recent, Order::Liked];
    let previous = *order;
    let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.), Sense::hover());
    let button = rect(bar.left() + 6., bar.top() + 3., 139., 34.);
    let id = ui.make_persistent_id("reply-order");
    let response = ui
        .interact(button, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Sort only the replies loaded in this conversation.");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, order.label()));
    let menu = Popup::menu(&response)
        .width(192.)
        .gap(3.)
        .frame(Frame::popup(ui.style()).corner_radius(16).inner_margin(6));
    let open = menu.is_open();
    if !ui.is_rect_visible(button) {
        if open {
            Popup::close_id(ui.ctx(), menu.get_id());
        }
        return false;
    }
    if response.hovered() || open {
        box_fill(ui, button, 17, LIGHT);
    }
    if response.has_focus() {
        border(ui, button, 17, INK);
    }
    let ink = if response.hovered() || open {
        INK
    } else {
        GREY
    };
    let label = text(
        ui,
        button.left() + 10.,
        button.center().y,
        order.label(),
        14.,
        true,
        ink,
    );
    glyph(
        ui,
        pos2(label.right() + 12., button.center().y),
        if open { I::ChevronUp } else { I::ChevronDown },
        16.,
        ink,
    );
    line(ui, bar.left(), bar.bottom() - 0.5, bar.width());

    menu.show(|ui| {
        ui.set_width(178.);
        ui.spacing_mut().item_spacing.y = 0.;
        let choices = OPTIONS.map(|option| id.with(option));
        let focused = ui.memory(|m| choices.iter().position(|id| m.has_focus(*id)));
        // Keep navigation inside the menu, including at either end.
        ui.memory_mut(|m| m.move_focus(FocusDirection::None));
        for (option, choice) in OPTIONS.into_iter().zip(choices) {
            let selected = *order == option;
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 38.), Sense::hover());
            let row = ui
                .interact(r, choice, Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            row.widget_info(|| {
                WidgetInfo::selected(WidgetType::SelectableLabel, true, selected, option.label())
            });
            if row.hovered() || row.has_focus() {
                box_fill(ui, r, 10, LIGHT);
            }
            text(
                ui,
                r.left() + 11.,
                r.center().y,
                option.label(),
                14.5,
                selected,
                INK,
            );
            if selected {
                glyph(ui, pos2(r.right() - 18., r.center().y), I::Check, 17., INK);
            }
            if row.clicked() {
                *order = option;
                ui.close();
            }
        }
        if !ui.should_close() && !ui.input(|i| i.key_pressed(Key::Escape)) {
            let i = focused.unwrap_or_else(|| OPTIONS.iter().position(|o| *o == previous).unwrap());
            let step = ui.input(|input| {
                if input.key_pressed(Key::ArrowUp)
                    || input.key_pressed(Key::Tab) && input.modifiers.shift
                {
                    OPTIONS.len() - 1
                } else if input.key_pressed(Key::ArrowDown) || input.key_pressed(Key::Tab) {
                    1
                } else {
                    0
                }
            });
            let selected = choices[(i + step) % OPTIONS.len()];
            ui.memory_mut(|m| m.request_focus(selected));
        }
        let (note, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.), Sense::hover());
        line(ui, note.left() + 10., note.top() + 1., note.width() - 20.);
        text(
            ui,
            note.left() + 11.,
            note.center().y + 1.,
            "Loaded replies only",
            12.5,
            false,
            GREY,
        );
    });
    previous != *order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(id: &str, parent: &str, time: i64, likes: u64) -> Post {
        let mut post = examples().remove(0);
        post.id = id.into();
        post.reply_to = (!parent.is_empty()).then(|| parent.into());
        post.created_at = chrono::DateTime::from_timestamp(time, 0).unwrap();
        post.likes = likes;
        post
    }

    fn ids(order: Order, posts: &[Post]) -> Vec<&str> {
        let mut refs: Vec<_> = posts.iter().collect();
        order.apply(&mut refs, "10");
        refs.into_iter().map(|p| p.id.as_str()).collect()
    }

    #[test]
    fn keeps_focal_post_and_stable_ties_without_changing_source_order() {
        let posts = [
            reply("10", "8", 0, 0),
            reply("11", "10", 1, 7),
            reply("13", "", 3, 9),
            reply("12", "10", 2, 7),
        ];
        assert_eq!(ids(Order::Recent, &posts), ["10", "13", "12", "11"]);
        assert_eq!(ids(Order::Liked, &posts), ["10", "13", "11", "12"]);
        assert_eq!(ids(Order::default(), &posts), ["10", "11", "13", "12"]);
        assert_eq!(ids(Order::Recent, &posts[1..]), ["11", "13", "12"]);
        assert!(ids(Order::Recent, &[]).is_empty());
    }

    #[test]
    fn nested_likes_and_timestamps_do_not_rerank_the_branch() {
        let posts = [
            reply("10", "", 0, 0),
            reply("16", "14", 6, 99),
            reply("11", "10", 1, 1),
            reply("12", "10", 2, 8),
            reply("14", "11", 4, 22),
            reply("15", "11", 5, 42),
            reply("13", "99", 3, 2),
        ];
        assert_eq!(
            ids(Order::Liked, &posts),
            ["10", "12", "13", "11", "14", "16", "15"]
        );
        assert_eq!(
            ids(Order::Recent, &posts),
            ["10", "13", "12", "11", "14", "16", "15"]
        );
        assert_eq!(
            ids(Order::Relevant, &posts),
            ["10", "16", "11", "12", "14", "15", "13"]
        );
    }

    #[test]
    fn duplicate_and_malformed_ids_cannot_claim_a_child() {
        let posts = [
            reply("10", "", 0, 0),
            reply("11", "10", 1, 1),
            reply("11", "10", 1, 1),
            reply("12", "11", 2, 8),
            reply("other", "10", 3, 2),
            reply("14", "other", 4, 22),
            reply("15", "15", 5, 42),
        ];
        assert_eq!(
            ids(Order::Liked, &posts),
            ["10", "15", "14", "12", "other", "11", "11"]
        );
    }

    #[test]
    fn forward_edges_cannot_form_cycles_and_long_chains_do_not_recurse() {
        let mut posts = vec![
            reply("10", "", 0, 0),
            reply("11", "12", 1, 1),
            reply("12", "11", 2, 2),
            reply("13", "10", 3, 3),
        ];
        assert_eq!(ids(Order::Recent, &posts), ["10", "13", "11", "12"]);
        posts.pop();
        posts[1].reply_to = Some("10".into());
        for i in 13..4096 {
            let mut child = posts.last().unwrap().clone();
            child.reply_to = Some(child.id);
            child.id = i.to_string();
            posts.push(child);
        }
        posts[1..].reverse();
        let ordered = ids(Order::Recent, &posts);
        assert_eq!(ordered.len(), posts.len());
        assert_eq!(ordered[1], "11");
        assert_eq!(ordered.last(), Some(&"4095"));
    }

    #[test]
    fn picker_accepts_keyboard_and_escape_without_confirming_changes() {
        let ctx = Context::default();
        configure(&ctx);
        let mut order = Order::default();
        let mut draw = |key: Option<Key>| {
            let input = RawInput {
                screen_rect: Some(rect(0., 0., 350., 300.)),
                events: key
                    .into_iter()
                    .map(|key| Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: Modifiers::NONE,
                    })
                    .collect(),
                ..Default::default()
            };
            let mut changed = false;
            let _ = ctx.run(input, |ctx| {
                CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                    changed |= picker(ui, &mut order);
                });
            });
            (order, changed, Popup::is_any_open(&ctx))
        };
        draw(None);
        draw(Some(Key::Tab));
        assert_eq!(draw(Some(Key::Enter)), (Order::Relevant, false, true));
        draw(None);
        draw(Some(Key::ArrowDown));
        assert_eq!(draw(Some(Key::Enter)), (Order::Recent, true, false));
        draw(None);
        draw(Some(Key::Tab));
        assert_eq!(draw(Some(Key::Space)), (Order::Recent, false, true));
        draw(Some(Key::ArrowDown));
        assert_eq!(draw(Some(Key::Escape)), (Order::Recent, false, false));
        draw(None);
        draw(Some(Key::Tab));
        draw(Some(Key::Enter));
        draw(Some(Key::ArrowUp));
        draw(Some(Key::ArrowUp));
        assert_eq!(draw(Some(Key::Enter)), (Order::Liked, true, false));
    }
}
