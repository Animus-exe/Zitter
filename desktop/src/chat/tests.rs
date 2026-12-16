use super::*;

#[test]
fn only_a_signed_in_user_can_request_chat_and_leaving_discards_it() {
    let mut app = App::with_stores(
        &Context::default(),
        Store::temporary_account(),
        Store::temporary_account(),
    );
    app.open_chat();
    assert!(matches!(app.chat.phase, Phase::Idle));
    app.session = Session::SignedIn;
    app.login.grant_for_test(false);
    app.service(Service::Chat, None);
    assert_eq!(app.desk, Desk::Chat);
    assert!(matches!(app.chat.phase, Phase::Requested));
    assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
    app.workspace(Desk::Feed);
    assert!(matches!(app.chat.phase, Phase::Idle));
}

fn click_in_chat(ctx: &Context, pos: Pos2, mut draw: impl FnMut(&mut Ui, Rect)) {
    let area = rect(0., 0., 560., 600.);
    for pressed in [None, Some(true), Some(false)] {
        let mut events = vec![Event::PointerMoved(pos)];
        if let Some(pressed) = pressed {
            events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
        }
        let input = RawInput {
            screen_rect: Some(area),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                draw(ui, area);
            });
        });
    }
}

#[test]
fn expanding_and_hiding_previews_do_not_request_another_load() {
    let ctx = Context::default();
    configure(&ctx);
    theme(&ctx, true);
    let mut chat = Chat {
        phase: Phase::List,
        rows: vec![Conversation {
            route: "/i/chat/100-200".into(),
            name: "Rae".into(),
            preview: "A long synthetic preview. ".repeat(12),
            time: None,
            unread: true,
        }],
        ..Default::default()
    };
    let click = |chat: &mut Chat, pos, allowed| {
        let mut action = None;
        click_in_chat(&ctx, pos, |ui, area| {
            if let Some(result) = chat.show(ui, area, allowed, &ChatBadgeStatus::Disabled) {
                action = Some(result);
            }
        });
        action
    };
    assert!(click(&mut chat, pos2(210., 200.), false).is_none());
    assert_eq!(chat.expanded, Some(0));
    assert!(click(&mut chat, pos2(486., 56.), false).is_none());
    assert!(chat.hide_previews && chat.expanded.is_none());
    assert!(matches!(
        click(&mut chat, pos2(528., 56.), false),
        Some(Action::Refresh)
    ));
    assert!(matches!(
        click(&mut chat, pos2(404., 56.), false),
        Some(Action::Access)
    ));
    assert!(chat.selected.is_none() && chat.hide_previews);
    assert!(matches!(
        click(&mut chat, pos2(210., 200.), true),
        Some(Action::Open(0))
    ));
    chat.selected = Some(0);
    chat.phase = Phase::Messages(messages());
    assert!(click(&mut chat, pos2(210., 150.), true).is_none());
    assert!(matches!(
        click(&mut chat, pos2(28., 56.), true),
        Some(Action::Back)
    ));
}

fn row() -> Conversation {
    Conversation {
        route: "/i/chat/100-200".into(),
        name: "Rae".into(),
        preview: "Sample".into(),
        time: None,
        unread: false,
    }
}

fn listed() -> App {
    let mut app = App::with_stores(
        &Context::default(),
        Store::temporary_account(),
        Store::temporary_account(),
    );
    app.session = Session::SignedIn;
    app.account.handle = "reader".into();
    app.account.id = "123".into();
    app.login.grant_for_test(false);
    app.open_chat();
    app.chat.phase = Phase::List;
    app.chat.rows = vec![row()];
    app
}

#[test]
fn preview_visibility_follows_the_account_across_visits_and_restarts() {
    let mut app = listed();
    app.store.data = serde_json::from_str(r#"{"dark":true}"#).unwrap();
    assert!(!app.store.data.hide_chat_previews);
    let toggle = |app: &mut App| {
        click_in_chat(&app.ctx.clone(), pos2(486., 56.), |ui, area| {
            app.chat_page(ui, area);
        });
    };
    toggle(&mut app);
    assert!(app.chat.hide_previews && app.store.data.hide_chat_previews);
    assert!(matches!(app.chat.phase, Phase::List));
    let saved = serde_json::to_string(&app.store.data).unwrap();
    assert!(!saved.contains("Sample") && !saved.contains("/i/chat/"));
    app.workspace(Desk::Feed);
    assert!(app.chat.rows.is_empty());
    assert!(!app.check_chat_access());
    app.open_chat();
    assert!(app.chat.hide_previews && app.chat.rows.is_empty());

    let mut restarted = listed();
    restarted.store.data = serde_json::from_str(&saved).unwrap();
    restarted.open_chat();
    assert!(restarted.chat.hide_previews);
    restarted.chat.phase = Phase::List;
    restarted.chat.rows = vec![row()];
    toggle(&mut restarted);
    assert!(!restarted.chat.hide_previews && !restarted.store.data.hide_chat_previews);

    app.workspace(Desk::Feed);
    app.store = Store::temporary_account();
    app.account.handle = "other".into();
    app.account.id = "456".into();
    app.open_chat();
    assert!(!app.chat.hide_previews);
    assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
}

#[test]
fn reselecting_locked_chat_does_not_retry_until_check_again() {
    let mut app = listed();
    app.chat.abandon(Failure::Locked);
    app.service(Service::Chat, None);
    assert!(matches!(app.chat.phase, Phase::Locked));
    assert!(app.chat.owner.is_none() && app.chat.rows.is_empty());
    app.request_chat_inbox();
    assert!(matches!(app.chat.phase, Phase::Requested));
    assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
}

#[test]
fn only_reselecting_the_same_pending_inbox_keeps_the_request() {
    let mut app = listed();
    app.chat.phase = Phase::Requested;
    app.open_chat();
    assert_eq!(app.chat.rows.len(), 1);
    assert!(matches!(app.chat.phase, Phase::Requested));
    app.account.id = "456".into();
    app.open_chat();
    assert!(app.chat.rows.is_empty());
    assert_eq!(app.chat.owner.as_ref().unwrap().id.as_str(), "456");
    app.chat.rows = vec![row()];
    app.chat.phase = Phase::List;
    app.open_chat();
    assert!(app.chat.rows.is_empty() && matches!(app.chat.phase, Phase::Requested));
    assert!(app.x.surface.is_none() && app.browser_requests.is_empty());
}

fn messages() -> Transcript {
    Transcript {
        rows: vec![zitter_api::chat::Message {
            sender: "Rae".into(),
            text: "Synthetic message".into(),
            mine: false,
            time: None,
        }],
    }
}

#[test]
fn reading_a_conversation_requires_separate_permission_and_a_listed_target() {
    let mut app = listed();
    assert!(!app.allow_chats());
    app.select_chat(0);
    assert!(app.chat.selected.is_none() && matches!(app.chat.phase, Phase::List));
    app.login.extras.chats = true;
    app.select_chat(1);
    assert!(app.chat.selected.is_none());
    app.chat.hide_previews = true;
    app.select_chat(0);
    assert_eq!(app.chat.selected, Some(0));
    assert!(matches!(app.chat.phase, Phase::Requested));
    assert!(app.back_from_chat());
    assert!(matches!(app.chat.phase, Phase::List) && app.chat.hide_previews);
    assert!(!app.back_from_chat());
    app.chat.rows[0].route = "/i/chat/requests".into();
    app.select_chat(0);
    assert!(app.chat.selected.is_none());
    assert!(app.x.surface.is_none() && app.x.pane.is_none() && app.browser_requests.is_empty());
}

#[test]
fn back_or_permission_revocation_discards_the_thread_and_keeps_previews_hidden() {
    let mut app = listed();
    app.login.extras.chats = true;
    app.chat.hide_previews = true;
    app.select_chat(0);
    app.chat.phase = Phase::Messages(messages());
    app.login.extras.chats = false;
    assert!(app.check_chat_access());
    assert!(matches!(app.chat.phase, Phase::List) && app.chat.selected.is_none());
    assert!(app.chat.hide_previews && app.chat.rows.len() == 1);
    app.login.extras.chats = true;
    app.select_chat(0);
    app.chat.phase = Phase::Messages(messages());
    assert!(app.back_from_chat());
    assert!(matches!(app.chat.phase, Phase::List) && app.chat.selected.is_none());
    app.select_chat(0);
    app.workspace(Desk::Feed);
    assert!(matches!(app.chat.phase, Phase::Idle) && app.chat.rows.is_empty());
}

#[test]
fn identity_change_or_suspension_purges_the_entire_inbox() {
    for change in 0..4 {
        let mut app = listed();
        app.login.extras.chats = true;
        app.select_chat(0);
        app.chat.phase = Phase::Messages(messages());
        match change {
            0 => app.account.handle = "other".into(),
            1 => app.account.id = "222".into(),
            2 => app.x.profile = Some("different".into()),
            _ => app.alerts.suspend(),
        }
        assert!(!app.check_chat_access());
        assert!(
            app.chat.rows.is_empty() && app.chat.owner.is_none() && app.chat.selected.is_none()
        );
        assert!(matches!(app.chat.phase, Phase::Failed(_)));
    }
}

#[test]
fn a_pin_prompt_and_a_timeout_are_different_states() {
    assert!(matches!(
        inbox_result("locked", "reader"),
        Ok(Some(Page::Locked))
    ));
    assert!(matches!(inbox_result("null", "reader"), Ok(None)));
    assert!(inbox_result("blocked", "reader").is_err());
    assert_eq!(
        inbox_result("mismatch", "reader").err().as_deref(),
        Some(ACCOUNT)
    );
    for detail in [INBOX_TIMEOUT, THREAD_TIMEOUT] {
        assert!(!detail.contains("PIN") && !detail.contains("protected"));
    }
}

#[test]
fn only_a_completed_inbox_can_survive_a_late_redraw() {
    let end = Instant::now();
    let late = end + Duration::from_millis(600);
    assert!(accept_queued_inbox(late, end, false, true));
    assert!(!accept_queued_inbox(late, end, true, true));
    assert!(!accept_queued_inbox(late, end, false, false));
    assert!(!accept_queued_inbox(
        end + Duration::from_secs(2),
        end,
        false,
        true
    ));
    assert!(accept_queued_inbox(end, late, true, false));
}

#[test]
fn native_lock_discards_all_content_and_offers_no_pin_input() {
    let ctx = Context::default();
    configure(&ctx);
    for width in [430., 760., 1000.] {
        let mut chat = writable(&ctx);
        chat.hide_previews = true;
        chat.abandon(Failure::Locked);
        let (action, text) = chat_frame(&ctx, &mut chat, width, vec![]);
        assert!(action.is_none() && chat.hide_previews);
        assert!(chat.selected.is_none() && chat.rows.is_empty() && chat.owner.is_none());
        assert!(chat.composer.is_none() && chat.inbox.is_none());
        assert!(text.contains("Chat is locked") && text.contains("Manage alerts"));
        assert!(text.contains("Check again") && !text.contains("Chat access"));
        assert!(!text.contains("Rae") && !text.contains("Synthetic message"));
        assert!(!ctx.wants_keyboard_input());
    }
}

#[test]
fn a_passcode_redirect_during_send_preserves_the_uncertainty_warning() {
    let mut chat = writable(&Context::default());
    chat.composer.as_mut().unwrap().mode = compose::Mode::Checking;
    chat.abandon(Failure::Locked);
    assert!(matches!(&chat.phase, Phase::Failed(text) if text.contains("Send unconfirmed")));
    assert!(chat.composer.is_none() && chat.owner.is_none() && chat.rows.is_empty());
}

#[test]
fn stale_conversation_links_are_not_followed() {
    let mut list = Snapshot { rows: vec![row()] };
    assert!(freshly_listed(&list, &row()));
    list.rows[0].route = "/i/chat/100-201".into();
    assert!(!freshly_listed(&list, &row()));
    list.rows[0] = row();
    list.rows[0].name = "Another person".into();
    assert!(!freshly_listed(&list, &row()));
}

fn writable(ctx: &Context) -> Chat {
    let mut row = row();
    row.unread = true;
    let owner = Owner {
        handle: Zeroizing::new("reader".into()),
        id: Zeroizing::new("100".into()),
    };
    let mut composer = Composer::new(ctx, &owner, &row, Instant::now());
    composer.mode = compose::Mode::Writing;
    composer.focus = true;
    Chat {
        phase: Phase::Messages(messages()),
        composer: Some(composer),
        owner: Some(owner),
        rows: vec![row],
        selected: Some(0),
        ..Default::default()
    }
}

fn chat_frame(
    ctx: &Context,
    chat: &mut Chat,
    width: f32,
    events: Vec<Event>,
) -> (Option<Action>, String) {
    let rect = rect(0., 0., width, 600.);
    let mut action = None;
    let out = ctx.run(
        RawInput {
            screen_rect: Some(rect),
            events,
            focused: true,
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                if let Some(result) = chat.show(ui, rect, true, &ChatBadgeStatus::Waiting) {
                    action = Some(result);
                }
            });
        },
    );
    assert!(out.platform_output.commands.is_empty());
    let text = out
        .shapes
        .into_iter()
        .filter_map(|s| match s.shape {
            Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ");
    (action, text)
}

#[test]
fn find_never_disposes_of_a_chat_draft_or_pending_send() {
    for width in [480., 900.] {
        let mut app = listed();
        let ctx = app.ctx.clone();
        configure(&ctx);
        app.chat = writable(&ctx);
        chat_frame(&ctx, &mut app.chat, width, vec![]);
        chat_frame(
            &ctx,
            &mut app.chat,
            width,
            vec![Event::Text("Unsent".into())],
        );
        app.search_current_view();
        assert_eq!(app.desk, Desk::Chat);
        chat_frame(&ctx, &mut app.chat, width, vec![]);
        let (action, text) = chat_frame(
            &ctx,
            &mut app.chat,
            width,
            vec![Event::Text("synthetic".into())],
        );
        assert!(action.is_none() && text.contains("1/1"), "{text}");
        assert!(app.chat.find.is_some() && !app.chat.filter.active());
        assert!(app.back_from_chat());
        assert!(app.chat.find.is_none());
        assert_eq!(app.chat.selected, Some(0));
        let composer = app.chat.composer.as_mut().unwrap();
        assert_eq!(composer.text.as_str(), "Unsent");
        composer.mode = compose::Mode::Checking;
        app.palette_action(palette::Command::Search);
        app.palette_action(palette::Command::Focus);
        assert_eq!(app.desk, Desk::Chat);
        assert!(matches!(
            app.chat.composer.as_ref().unwrap().mode,
            compose::Mode::Checking
        ));
        assert!(!app.search_active && app.browser_requests.is_empty());
    }
}

#[test]
fn native_editor_keeps_press_and_send_distinct_and_drops_undo_history() {
    for width in [480., 760., 1000.] {
        let ctx = Context::default();
        configure(&ctx);
        theme(&ctx, width > 500.);
        let mut chat = writable(&ctx);
        let (_, headers) = chat_frame(&ctx, &mut chat, width, vec![]);
        assert!(headers.contains("Prepare") && headers.contains("Rae"));
        assert_eq!(headers.contains("Opening a chat"), width >= 760.);
        assert!(ctx.memory(|m| m.has_focus(compose::input_id())));
        let (action, _) = chat_frame(
            &ctx,
            &mut chat,
            width,
            vec![Event::Text("Only here".into())],
        );
        assert!(action.is_none());
        assert_eq!(chat.composer.as_ref().unwrap().text.as_str(), "Only here");
        let state = text_edit::TextEditState::load(&ctx, compose::input_id()).unwrap();
        let sample = (Default::default(), "Only here".to_string());
        assert!(state.undoer().has_undo(&sample));
        let pos = pos2(width - 65., 521.);
        let mut clicked = None;
        for pressed in [true, false] {
            let (action, _) = chat_frame(
                &ctx,
                &mut chat,
                width,
                vec![
                    Event::PointerMoved(pos),
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    },
                ],
            );
            clicked = action.or(clicked);
        }
        assert!(matches!(
            clicked,
            Some(Action::Compose(compose::Press::Prepare))
        ));
        chat.composer.as_mut().unwrap().mode = compose::Mode::Review;
        let (_, review) = chat_frame(&ctx, &mut chat, width, vec![]);
        assert!(review.contains("Send this message to Rae?") && review.contains("Edit"));
        drop(chat);
        assert!(!state.undoer().has_undo(&sample));
        assert!(text_edit::TextEditState::load(&ctx, compose::input_id()).is_none());
        assert!(!ctx.memory(|m| m.has_focus(compose::input_id())));
    }
}

#[test]
fn read_only_transcript_has_no_draft_editor_and_closes_when_access_ends() {
    let mut app = listed();
    app.login.extras.chats = true;
    app.account.id = "100".into();
    app.chat = writable(&app.ctx);
    app.chat.composer.as_mut().unwrap().mode = compose::Mode::ReadOnly;
    assert!(app.check_chat_access());
    assert!(app.chat.composer.as_ref().is_some_and(Composer::read_only));
    for width in [460., 800., 1000.] {
        let (_, text) = chat_frame(&app.ctx, &mut app.chat, width, vec![]);
        assert!(text.contains("Read only") && text.contains("Synthetic message"));
        assert!(!text.contains("Prepare") && !text.contains("Write a message"));
        assert!(!app.ctx.memory(|m| m.has_focus(compose::input_id())));
    }
    app.login.extras.chats = false;
    assert!(app.check_chat_access());
    assert!(app.chat.composer.is_none() && app.chat.selected.is_none());
}

#[test]
fn a_new_confirmed_transcript_updates_the_list_but_never_writes_to_drafts() {
    let mut app = listed();
    app.login.extras.chats = true;
    app.login.extras.chat_send = true;
    app.account.id = "100".into();
    app.chat = writable(&app.ctx);
    app.chat.accept_messages(messages());
    assert_eq!(app.chat.rows[0].preview, "Synthetic message");
    assert!(!app.chat.rows[0].unread);
    app.chat
        .composer
        .as_mut()
        .unwrap()
        .text
        .push_str("private input");
    app.login.extras.chat_send = false;
    assert!(app.check_chat_access());
    assert!(app.chat.composer.is_none());
    assert!(matches!(app.chat.phase, Phase::Messages(_)));
    app.chat.abandon(Failure::Changed);
    assert!(app.chat.rows.is_empty() && app.chat.owner.is_none() && app.chat.selected.is_none());
    assert!(app.store.data.drafts.is_empty() && app.browser_requests.is_empty());
}

#[test]
fn alert_clicks_never_discard_chat_or_open_a_second_page_during_send() {
    use compose::Mode;
    for service in [Service::Notifications, Service::Chat] {
        for mode in [
            Mode::Writing,
            Mode::Preparing,
            Mode::Review,
            Mode::Clearing,
            Mode::Sending,
            Mode::Checking,
            Mode::Stopped("Failed"),
        ] {
            let mut app = listed();
            app.account.id = "100".into();
            app.login.extras.chats = true;
            app.login.extras.chat_send = true;
            app.store.data.notices.enabled = true;
            app.chat = writable(&app.ctx);
            let composer = app.chat.composer.as_mut().unwrap();
            composer.text.push_str("private draft");
            composer.mode = mode;
            assert!(app.chat.protects_draft());
            app.click_alert_for_test(service);
            assert_eq!(app.desk, Desk::Chat);
            assert!(app.x.pane.is_none() && app.browser_requests.is_empty());
            assert!(app.toast.is_some());
            assert_eq!(app.chat.selected, Some(0));
            let composer = app.chat.composer.as_mut().unwrap();
            assert_eq!(composer.text.as_str(), "private draft");
            assert_eq!(composer.mode, mode);
            composer.text.zeroize();
            composer.mode = Mode::Writing;
            assert!(!app.chat.protects_draft());
        }
    }
}

#[test]
fn revoking_chat_access_drops_the_open_transcript_even_during_a_search() {
    let mut app = listed();
    app.chat = writable(&app.ctx);
    app.account.id = "100".into();
    app.login.extras.chats = true;
    app.find_chat();
    assert!(app.chat.find.is_some());
    app.login.extras.chats = false;
    assert!(app.check_chat_access());
    assert!(app.chat.find.is_none() && app.chat.composer.is_none());
    assert!(matches!(app.chat.phase, Phase::List) && app.chat.selected.is_none());
}
