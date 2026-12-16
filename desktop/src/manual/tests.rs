//! Pure state-machine tests. No WebKit view, account store or real actions.
use super::*;

pub(super) fn fixture() -> (App, Post) {
    let mut app = App::with_stores(
        &Context::default(),
        Store::temporary_account(),
        Store::temporary_account(),
    );
    app.session = Session::SignedIn;
    app.account.handle = "reader".into();
    app.account.id = "42".into();
    app.login.grant_for_test(true);
    let mut post = examples().remove(0);
    post.id = "2006696907371447506".into();
    post.likes = 12;
    let mut other = post.clone();
    other.id = "2006696907371447507".into();
    app.posts = vec![post.clone(), other];
    app.store.data.saved = app.posts.clone();
    app.cache.insert(
        Source::Profile,
        Page {
            posts: app.posts.clone(),
            next: None,
        },
    );
    (app, post)
}

fn assert_state(app: &App, post: &Post, liked: bool) {
    assert_eq!(app.liked.contains(&post.id), liked);
    for rows in [
        &app.posts,
        &app.store.data.saved,
        &app.cache[&Source::Profile].posts,
    ] {
        assert_eq!(rows[0].likes, post.likes + u64::from(liked));
        assert_eq!(rows[0].reposts, post.reposts);
        assert_eq!(rows[1].likes, post.likes);
        assert!(!app.liked.contains(&rows[1].id));
    }
    assert!(app.x.surface.is_none() && app.x.pane.is_none());
    assert!(app.browser_requests.is_empty());
}

fn pending(app: &mut App, post: &Post, phase: Phase) {
    let now = Instant::now();
    app.manual.like = Some(PendingLike {
        owner: app.like_owner(),
        resolved: None,
        post: post.clone(),
        liked: !app.liked.contains(&post.id),
        receiver: None,
        deadline: now + Duration::from_secs(7),
        check_at: now,
        phase,
        path: "/home".into(),
    });
}

// None simulates WebKit disconnecting before it returns a result.
fn receive(app: &mut App, result: Option<Result<&str, &str>>) {
    let (tx, rx) = mpsc::sync_channel(1);
    if let Some(result) = result {
        tx.send(result.map(str::to_owned).map_err(str::to_owned))
            .unwrap();
    }
    drop(tx);
    app.manual.like.as_mut().unwrap().receiver = Some(rx);
    app.poll_like(&app.ctx.clone());
}

#[test]
fn confirmation_adjusts_all_copies_once_in_either_direction() {
    let (mut app, post) = fixture();
    for liked in [true, true, false, false] {
        app.confirm_like(&post, liked);
        assert_state(&app, &post, liked);
    }
}

#[test]
fn a_press_waits_for_stable_confirmation_without_optimistic_counts() {
    let (mut app, post) = fixture();
    pending(&mut app, &post, Phase::Press);
    for response in ["pressed", "ready", "matched"] {
        receive(&mut app, Some(Ok(response)));
        assert!(app.heart_pending(&post));
        assert!(!app.heart_pending(&app.posts[1]));
        assert_state(&app, &post, false);
    }
    assert!(app.manual.like.as_ref().unwrap().phase == Phase::Confirm);
    receive(&mut app, Some(Ok("matched")));
    assert!(!app.heart_pending(&post));
    assert_state(&app, &post, true);
    app.poll_like(&app.ctx.clone());
    assert_state(&app, &post, true);
    // A matching state reported without a press needs no second toggle.
    pending(&mut app, &post, Phase::Press);
    receive(&mut app, Some(Ok("matched")));
    assert_state(&app, &post, false);
    assert!(app.manual.like.is_none());
}

#[test]
fn disconnect_missing_ambiguous_and_unstable_results_never_change_counts() {
    let (mut app, post) = fixture();
    for liked in [false, true] {
        app.confirm_like(&post, liked);
        for (phase, result) in [
            (Phase::Press, None),
            (Phase::Press, Some(Err("synthetic failure"))),
            (Phase::Press, Some(Ok("missing"))),
            (Phase::Press, Some(Ok("ambiguous"))),
            (Phase::Check, Some(Ok("pressed"))),
            (Phase::Confirm, Some(Ok("unknown"))),
        ] {
            pending(&mut app, &post, phase);
            receive(&mut app, result);
            assert!(app.manual.like.is_none());
            assert_state(&app, &post, liked);
        }
    }
}

#[test]
fn unstable_confirmation_resumes_read_only_checks_until_two_matches() {
    let (mut app, post) = fixture();
    pending(&mut app, &post, Phase::Confirm);
    let deadline = app.manual.like.as_ref().unwrap().deadline;
    for transient in ["ready", "ambiguous", "missing"] {
        receive(&mut app, Some(Ok(transient)));
        let job = app.manual.like.as_ref().unwrap();
        assert!(job.phase == Phase::Check && job.receiver.is_none());
        assert_eq!(job.deadline, deadline);
        assert!(app.manual.target.is_none());
        assert_state(&app, &post, false);
        receive(&mut app, Some(Ok("matched")));
        assert!(app.manual.like.as_ref().unwrap().phase == Phase::Confirm);
        assert_state(&app, &post, false);
    }
    receive(&mut app, Some(Ok("matched")));
    assert!(!app.heart_pending(&post));
    assert_state(&app, &post, true);
}

#[test]
fn mismatch_suspends_controls_and_late_matches_are_discarded() {
    let (mut app, post) = fixture();
    pending(&mut app, &post, Phase::Confirm);
    app.manual.like.as_mut().unwrap().deadline = Instant::now();
    receive(&mut app, Some(Ok("matched")));
    assert!(app.manual.like.is_none());
    assert_state(&app, &post, false);

    pending(&mut app, &post, Phase::Press);
    receive(&mut app, Some(Ok("account")));
    assert!(app.alerts.suspended());
    assert!(app.manual.like.is_none());
    assert_state(&app, &post, false);
    pending(&mut app, &post, Phase::Confirm);
    receive(&mut app, Some(Ok("matched")));
    assert_state(&app, &post, false);

    app.alerts.verified();
    app.session = Session::Demo;
    pending(&mut app, &post, Phase::Confirm);
    receive(&mut app, Some(Ok("matched")));
    assert!(app.manual.like.is_none());
    assert_state(&app, &post, false);
}

#[test]
fn focused_input_without_a_connected_view_cannot_initiate_or_retry_a_press() {
    let (mut app, post) = fixture();
    let ctx = app.ctx.clone();
    let _ = ctx.run(
        RawInput {
            focused: true,
            ..Default::default()
        },
        |_| {
            app.request_like(&post);
            app.press_like(post.clone(), true, None);
        },
    );
    assert!(app.manual.like.is_none());
    pending(&mut app, &post, Phase::Check);
    app.poll_like(&ctx);
    assert!(app.manual.like.is_none());
    assert_state(&app, &post, false);
}

#[test]
fn opting_out_prevents_a_like_and_discards_pending_confirmation() {
    let (mut app, post) = fixture();
    assert!(app.allow_likes());
    pending(&mut app, &post, Phase::Confirm);
    app.login.grant_for_test(false);
    assert!(app.login.scripting_allowed());
    assert!(!app.allow_likes());
    receive(&mut app, Some(Ok("matched")));
    assert!(app.manual.like.is_none());
    assert_state(&app, &post, false);

    app.request_like(&post);
    app.press_like(post.clone(), true, None);
    assert!(app.manual.like.is_none() && app.manual.target.is_none());
    assert_state(&app, &post, false);
}

#[test]
fn a_late_matching_response_cannot_follow_an_account_or_profile_change() {
    for change in 0..3 {
        let (mut app, post) = fixture();
        pending(&mut app, &post, Phase::Confirm);
        match change {
            0 => app.account.id.push('7'),
            1 => app.account.handle = "another".into(),
            _ => app.x.profile = Some("changed".into()),
        }
        receive(&mut app, Some(Ok("matched")));
        assert!(!app.heart_in_flight());
        assert_state(&app, &post, false);
    }
}
