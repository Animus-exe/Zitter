use super::*;
use eframe::egui::text::{CCursor, CCursorRange};

fn draft(ctx: &Context) -> Composer {
    let owner = Owner {
        handle: Zeroizing::new("reader".into()),
        id: Zeroizing::new("100".into()),
    };
    let recipient = Conversation {
        route: "/i/chat/100-200".into(),
        name: "Rae".into(),
        preview: String::new(),
        time: None,
        unread: false,
    };
    let mut editor = Composer::new(ctx, &owner, &recipient, Instant::now());
    editor.mode = Mode::Writing;
    editor.focus = true;
    editor
}

fn frame(ctx: &Context, editor: &mut Composer, width: f32, events: Vec<Event>) {
    let screen = rect(0., 0., width.max(700.), 600.);
    let bar = rect(screen.right() - width, 480., width, 120.);
    let _ = ctx.run(
        RawInput {
            screen_rect: Some(screen),
            focused: true,
            events,
            ..Default::default()
        },
        |ctx| {
            CentralPanel::default().frame(Frame::NONE).show(ctx, |ui| {
                assert!(editor.footer(ui, bar, "Rae").is_none());
            });
        },
    );
}

fn click(ctx: &Context, editor: &mut Composer, width: f32, point: Pos2) {
    frame(ctx, editor, width, vec![Event::PointerMoved(point)]);
    for pressed in [true, false] {
        frame(
            ctx,
            editor,
            width,
            vec![Event::PointerButton {
                pos: point,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }],
        );
    }
    frame(ctx, editor, width, vec![]);
}

fn key(ctx: &Context, editor: &mut Composer, width: f32, key: Key, modifiers: Modifiers) {
    for pressed in [true, false] {
        frame(
            ctx,
            editor,
            width,
            vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }],
        );
    }
}

fn open(ctx: &Context, editor: &mut Composer, width: f32) -> Id {
    let input = compose::input_id();
    let picker = input.with("emoji-picker");
    let button = ctx.read_response(picker.with("trigger")).unwrap().rect;
    let field = ctx.read_response(input).unwrap().interact_rect;
    assert!(field.right() < button.left());
    click(ctx, editor, width, button.center());
    assert!(Popup::is_id_open(ctx, picker));
    let search = picker.with("search");
    assert!(ctx.memory(|m| m.has_focus(search)));
    let popup = ctx.memory(|m| m.area_rect(picker)).unwrap();
    assert!(ctx.content_rect().contains_rect(popup));
    search
}

#[test]
fn emoji_replaces_selection_without_preparing_or_sending() {
    // Minimum two-pane thread width, compact conversation and large desktop.
    for width in [455., 600., 910.] {
        let ctx = Context::default();
        configure(&ctx);
        theme(&ctx, width > 500.);
        let mut editor = draft(&ctx);
        frame(&ctx, &mut editor, width, vec![]);
        frame(
            &ctx,
            &mut editor,
            width,
            vec![Event::Text("Hi Rae!".into())],
        );
        let id = compose::input_id();
        let mut state = TextEdit::load_state(&ctx, id).unwrap();
        state
            .cursor
            .set_char_range(Some(CCursorRange::two(CCursor::new(3), CCursor::new(6))));
        state.store(&ctx, id);
        let search = open(&ctx, &mut editor, width);
        frame(
            &ctx,
            &mut editor,
            width,
            vec![Event::Text("developer".into())],
        );
        assert_eq!(editor.text.as_str(), "Hi Rae!");
        editor.warning = Some("Stale warning");
        key(&ctx, &mut editor, width, Key::Enter, Modifiers::NONE);
        assert_eq!(editor.text.as_str(), "Hi 👩🏽‍💻!");
        assert_eq!(editor.mode, Mode::Writing);
        assert!(editor.warning.is_none() && !Popup::is_any_open(&ctx));
        assert!(TextEdit::load_state(&ctx, search).is_none());
        assert!(ctx.memory(|m| m.has_focus(id)));
        key(&ctx, &mut editor, width, Key::Z, Modifiers::COMMAND);
        assert_eq!(editor.text.as_str(), "Hi Rae!");
        key(
            &ctx,
            &mut editor,
            width,
            Key::Z,
            Modifiers::COMMAND | Modifiers::SHIFT,
        );
        frame(&ctx, &mut editor, width, vec![Event::Text(" OK".into())]);
        assert_eq!(editor.text.as_str(), "Hi 👩🏽‍💻 OK!");
    }
}

#[test]
fn dismissal_and_switching_recipient_clear_picker_search_and_undo() {
    let ctx = Context::default();
    configure(&ctx);
    let mut editor = draft(&ctx);
    let width = 455.;
    frame(&ctx, &mut editor, width, vec![]);
    frame(
        &ctx,
        &mut editor,
        width,
        vec![Event::Text("Local draft".into())],
    );
    let search = open(&ctx, &mut editor, width);
    frame(&ctx, &mut editor, width, vec![Event::Text("secret".into())]);
    key(&ctx, &mut editor, width, Key::Escape, Modifiers::NONE);
    assert_eq!(editor.text.as_str(), "Local draft");
    assert!(TextEdit::load_state(&ctx, search).is_none());
    open(&ctx, &mut editor, width);
    // Clicking the underlying Prepare button only closes the popup.
    click(&ctx, &mut editor, width, pos2(635., 520.));
    assert!(!Popup::is_any_open(&ctx));
    assert_eq!(editor.mode, Mode::Writing);
    open(&ctx, &mut editor, width);
    frame(
        &ctx,
        &mut editor,
        width,
        vec![Event::Text("private".into())],
    );
    let retained = TextEdit::load_state(&ctx, search).unwrap();
    let sample = (Default::default(), "private".to_string());
    assert!(retained.undoer().has_undo(&sample));
    drop(editor);
    assert!(!retained.undoer().has_undo(&sample));
    assert!(!Popup::is_any_open(&ctx));
    assert!(!ctx.memory(|m| m.has_focus(search)));
    assert!(TextEdit::load_state(&ctx, search).is_none());
    assert!(TextEdit::load_state(&ctx, compose::input_id()).is_none());
    let mut other = draft(&ctx);
    frame(&ctx, &mut other, width, vec![]);
    open(&ctx, &mut other, width);
    key(&ctx, &mut other, width, Key::Enter, Modifiers::NONE);
    assert_eq!(other.text.as_str(), "😀");
}

#[test]
fn an_over_limit_emoji_stays_intact_in_the_draft_and_cannot_be_prepared() {
    let ctx = Context::default();
    configure(&ctx);
    let mut editor = draft(&ctx);
    let width = 455.;
    frame(&ctx, &mut editor, width, vec![]);
    let prefix = "a".repeat(2047);
    frame(&ctx, &mut editor, width, vec![Event::Text(prefix.clone())]);
    open(&ctx, &mut editor, width);
    frame(
        &ctx,
        &mut editor,
        width,
        vec![Event::Text("developer".into())],
    );
    key(&ctx, &mut editor, width, Key::Enter, Modifiers::NONE);
    assert_eq!(editor.text.as_str(), format!("{prefix}👩🏽‍💻"));
    click(&ctx, &mut editor, width, pos2(635., 520.));
    assert_eq!(editor.mode, Mode::Writing);
}

#[test]
fn the_picker_never_appears_after_preparation_or_in_a_read_only_chat() {
    let ctx = Context::default();
    configure(&ctx);
    let mut editor = draft(&ctx);
    editor.text.push_str("Keep this 👋");
    for mode in [
        Mode::ReadOnly,
        Mode::Inspecting,
        Mode::Preparing,
        Mode::Review,
        Mode::Clearing,
        Mode::Sending,
        Mode::Checking,
        Mode::Stopped("Expired"),
    ] {
        editor.mode = mode;
        frame(&ctx, &mut editor, 455., vec![]);
        let picker = compose::input_id().with("emoji-picker");
        assert!(ctx.read_response(picker.with("trigger")).is_none());
        assert!(!Popup::is_any_open(&ctx));
        assert_eq!(editor.text.as_str(), "Keep this 👋");
    }
}
