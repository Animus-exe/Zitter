//! WebKit on macOS cancels file inputs unless its UI delegate supplies a panel.
//! Only WebKit receives the user's selection. No files are opened by Zitter.
use super::{ZitterNavigationDelegate, allowed, signing_in};
use block2::{DynBlock, RcBlock};
use objc2::{
    DefinedClass, MainThreadOnly, Message,
    rc::{Retained, Weak},
};
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel};
use objc2_foundation::{NSArray, NSString, NSURL};
use objc2_web_kit::{WKFrameInfo, WKOpenPanelParameters, WKWebView};
use std::{cell::Cell, ptr};

type Completion = DynBlock<dyn Fn(*mut NSArray<NSURL>)>;

fn trusted_frame(main: bool, scheme: &str, host: &str, port: isize) -> bool {
    main && scheme == "https" && host == "x.com" && matches!(port, 0 | 443)
}

/// Check the actual initiating frame independently of the destination URL.
pub(super) fn x_main_frame(view: &WKWebView, frame: &WKFrameInfo) -> bool {
    // SAFETY: WebKit supplies this frame for a main-thread delegate call.
    unsafe {
        let origin = frame.securityOrigin();
        trusted_frame(
            frame.isMainFrame(),
            &origin.protocol().to_string(),
            &origin.host().to_string(),
            origin.port(),
        ) && frame.webView().is_some_and(|owner| ptr::eq(&*owner, view))
            && frame.request().URL().is_some_and(|url| allowed(&url, true))
    }
}

fn can_attach(page: &NSURL, visible: bool) -> bool {
    visible && allowed(page, true) && !signing_in(page)
}

fn current_page(view: &WKWebView) -> Option<Retained<NSURL>> {
    let window = view.window()?;
    let visible =
        window.isVisible() && !window.isMiniaturized() && !view.isHiddenOrHasHiddenAncestor();
    // SAFETY: WKWebView and the parent window are borrowed on the main thread.
    unsafe { view.URL() }.filter(|url| can_attach(url, visible) && !unsafe { view.isLoading() })
}

pub(super) fn open(
    delegate: &ZitterNavigationDelegate,
    view: &WKWebView,
    params: &WKOpenPanelParameters,
    frame: &WKFrameInfo,
    completion: &Completion,
) {
    let cancel = || completion.call((ptr::null_mut(),));
    let Some(page) = current_page(view) else {
        return cancel();
    };
    let Some(window) = view
        .window()
        .filter(|w| w.isKeyWindow() && w.attachedSheet().is_none())
    else {
        return cancel();
    };
    if delegate.ivars().popup.borrow().is_some()
        || unsafe { params.allowsDirectories() }
        || !x_main_frame(view, frame)
    {
        return cancel();
    }

    let panel = NSOpenPanel::openPanel(view.mtm());
    panel.setMessage(Some(&NSString::from_str(
        "Choose files to share with x.com.",
    )));
    panel.setCanChooseFiles(true);
    panel.setCanChooseDirectories(false);
    panel.setCanCreateDirectories(false);
    panel.setTreatsFilePackagesAsDirectories(true);
    panel.setAllowsMultipleSelection(unsafe { params.allowsMultipleSelection() });

    // A sheet can outlive a navigation or sign-out. Keep the completion block
    // alive but never keep a disconnected WebKit view alive for it.
    let owner = Weak::from_retained(&view.retain());
    let pending = Cell::new(Some((panel.clone(), completion.copy())));
    let done = RcBlock::new(move |response: NSModalResponse| {
        let Some((panel, completion)) = pending.take() else {
            return;
        };
        let current = owner.load().and_then(|view| current_page(&view));
        finish(
            &completion,
            response,
            current.as_ref() == Some(&page),
            || panel.URLs(),
        );
    });
    panel.beginSheetModalForWindow_completionHandler(&window, &done);
}

fn finish(
    completion: &Completion,
    response: NSModalResponse,
    same_page: bool,
    selection: impl FnOnce() -> Retained<NSArray<NSURL>>,
) {
    let files = (response == NSModalResponseOK && same_page)
        .then(selection)
        .filter(|urls| {
            urls.count() > 0
                && (0..urls.count()).all(|i| {
                    let file = urls.objectAtIndex(i);
                    file.isFileURL() && !file.hasDirectoryPath()
                })
        });
    completion.call((files
        .as_ref()
        .map_or(ptr::null_mut(), |urls| Retained::as_ptr(urls).cast_mut()),));
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::{ClassType, sel};
    use objc2_app_kit::{NSModalResponseAbort, NSModalResponseCancel};
    use std::rc::Rc;

    fn url(raw: &str) -> Retained<NSURL> {
        NSURL::URLWithString(&NSString::from_str(raw)).unwrap()
    }

    #[test]
    fn only_the_visible_x_main_frame_can_choose_attachments() {
        assert!(
            ZitterNavigationDelegate::class()
                .instance_method(
                    sel!(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:)
                )
                .is_some()
        );
        assert!(trusted_frame(true, "https", "x.com", 0));
        assert!(trusted_frame(true, "https", "x.com", 443));
        assert!(!trusted_frame(false, "https", "x.com", 443));
        assert!(!trusted_frame(true, "https", "x.com", 8443));
        assert!(!trusted_frame(true, "http", "x.com", 0));
        assert!(!trusted_frame(true, "https", "sub.x.com", 0));
        for page in [
            "https://x.com/compose/post",
            "https://x.com/i/grok",
            "https://x.com/intent/post",
        ] {
            assert!(can_attach(&url(page), true));
            assert!(!can_attach(&url(page), false));
        }
        for page in [
            "https://x.com/i/flow/login",
            "https://x.com/i/jf/onboarding/web",
            "https://appleid.apple.com/",
            "https://x.com.example/",
        ] {
            assert!(!can_attach(&url(page), true));
        }
    }

    #[test]
    fn cancel_abort_and_navigation_never_request_the_selection() {
        let result = Rc::new(Cell::new(None));
        let observed = result.clone();
        let done =
            RcBlock::new(move |urls: *mut NSArray<NSURL>| observed.set(Some(!urls.is_null())));
        for (response, active) in [
            (NSModalResponseCancel, true),
            (NSModalResponseAbort, true),
            (NSModalResponseOK, false),
        ] {
            finish(&done, response, active, || panic!("selection requested"));
            assert_eq!(result.take(), Some(false));
        }
    }

    #[test]
    fn only_confirmed_local_file_urls_are_forwarded_together() {
        let result = Rc::new(Cell::new(None));
        let observed = result.clone();
        let done = RcBlock::new(move |urls: *mut NSArray<NSURL>| {
            // SAFETY: finish holds the simulated selection through this call.
            let count = unsafe { urls.as_ref() }.map(NSArray::count);
            observed.set(Some(count));
        });
        for (raw, accepted) in [
            (vec!["file:///dummy.png"], Some(1)),
            (vec!["file:///dummy.png", "file:///clip.mov"], Some(2)),
            (vec![], None),
            (vec!["file:///folder/"], None),
            (vec!["file:///dummy.png", "https://x.com/"], None),
        ] {
            finish(&done, NSModalResponseOK, true, || {
                NSArray::from_retained_slice(&raw.into_iter().map(url).collect::<Vec<_>>())
            });
            assert_eq!(result.take(), Some(accepted));
        }
    }
}
