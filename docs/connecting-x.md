# Using Zitter on Mac

**Zitter 0.30.4 · Mac build 100**

[Sign in](#sign-in) · [Read and search](#read-and-search) · [Chat](#chat) · [Post and reply](#publish-a-text-post-or-reply) · [Set up alerts](#desktop-notifications) · [Storage and privacy](#storage-and-privacy)

You’ll see X’s own forms during sign-in, password recovery and verification. Once you’re signed in, you read and write in Zitter’s native interface. Behind the scenes, Zitter uses your Mac’s built-in WebKit to load X and carry out the actions you choose.

**Account risk.** [X’s automation rules](https://help.x.com/en/rules-and-policies/x-automation) prohibit non-API automation, including website scripting, and prohibit automated likes. Violations can lead to **permanent account suspension**. Zitter’s unofficial scripts carry that risk even when you initiate each action manually. This build is not ready for production. Choose **Not now** and then **Explore the offline demo** to evaluate it without a real login. See [account access and privacy notes](../README.md#account-access-and-privacy).

## Sign in

1. Open **Zitter.app** on macOS 11 or later. Review the account risk and the [access choices](#choose-access-to-x) on the first screen. If you choose to connect, turn on **Allow website scripting**. No account actions are required for reading.
2. Leave **Stay signed in on this Mac** enabled to resume after quitting. Turn it off before signing in to use a temporary WebKit session.
3. Choose **Continue with X**. Use your X username and password or Apple if available. Enter credentials and verification codes only on the provider’s own form. **Back** leaves sign-in.
4. After X loads Home, Zitter verifies the account before opening the native timeline. If verification stalls, choose **Try again** or use **Back** to return to sign-in.

### If you use Google

**I usually sign in with Google** explains how to access the same X account. If you already have an X password, choose **Sign in with an X password**. Otherwise choose **Set up a password on X** and follow [X’s password recovery guidance for Google-linked accounts](https://help.x.com/en/managing-your-account/sso). Return to **Sign in** after setting the password.

If you sign in with Google in your browser, you’ll stay signed in there. Zitter can’t import that session. [Google prohibits embedded OAuth](https://developers.google.com/identity/protocols/oauth2/policies#use-secure-browsers), and [X’s browser authorization flow](https://docs.x.com/fundamentals/authentication/oauth-2-0/authorization-code) requires a registered client. This build has no X developer key.

### Choose access to X

All permissions start off. **Allow website scripting** enables signed-in reading, including chat previews and background checks. Turn on only the actions you want. Selecting **Not now** discards the proposed choices. At any time after sign-in, open **Settings → Access to X** to change them.

When upgrading from a build with grouped permissions, review access once before Zitter reconnects. No previous action switch carries over automatically. **Resume X session** applies your choices to your saved login. This keeps the saved account and its local library. A private session keeps choices in memory only.

| Account action | What it permits |
| --- | --- |
| Follow | Follow a public account from its profile. |
| Unfollow | Use the inline unfollow controls on a profile. |
| Like & unlike | Click the heart once to like a post or remove your like. |
| Repost & undo | Share a post with your followers or undo a repost in one click. |
| Post | Prepare and publish an original post after review. |
| Reply | Send a reply in one click from either editor. Attaching images also requires Photos. |
| Quote | Publish a comment with a link to the original post. Pressing Post in the inline editor submits it immediately. |
| Photos | Upload selected images with a post or reply. Turning off both Post and Reply clears this choice. |

Open **Optional features** for bookmarks and chat. **Reset optional features** clears just these permissions. Choose **Done** to return to the main list.

| Optional feature | What it permits |
| --- | --- |
| Use X bookmarks | Read and change your X bookmarks separately from local saves. |
| Read full chat conversations | Open a selected conversation. X may mark it as read. |
| Allow sending chat messages | Prepare and send text in supported direct conversations. Requires full chat access. |
| Grok · locked | Unavailable while integration is in progress. |

### Resume or remove a session

Turning off website scripting stops account activity. Your saved login stays on this Mac. If you’re using a private session, turning off scripting ends it.

Zitter remembers one login. When you reopen the app, it checks your handle and, if available, your numeric X ID before opening your library. A changed handle, a missing ID or an expired session can prevent that check from succeeding. A handle alone can’t tell Zitter if X has reassigned it.

**Stuck on verification?** Choose **Try again**. Zitter pauses automatic checks after 12 seconds once Home is ready. Take as long as you need on the sign-in form.

- If you closed the app before verification finished, choose **Resume X session**. A fresh sign-in may need up to six seconds to finish saving when you quit.
- **Copy important drafts before signing out.** Use the account menu’s **Sign out of Zitter** or the welcome screen’s **Forget saved login**. Confirm to remove the local session and stop account checks. Other devices stay signed in.
- If removal was interrupted, Zitter retries at startup. Use **Retry clearing sign-in** if necessary. Close other copies of Zitter if a login is already in use.

## Read and search

### Find your way around Home

| To do this | Try this |
| --- | --- |
| Switch timelines | Choose **For you** or **Following**. Outside a text field, use **⌥⌘1** or **⌥⌘2**. Both are in the **Go** menu. |
| Filter posts you’ve loaded | Open the filter menu and pick **As shown on X**, **Popular**, **Originals** or **Media**. Smart feeds match words or accounts locally. |
| Load older posts | Scroll near the bottom or choose **Load older posts**. In the default order, press **J** once more on the last post. Holding the key won’t load page after page. |
| Scroll Home with the keyboard | Use **Page Down** or **Page Up** outside a text field. On a compact Mac keyboard use **Fn + ↓** or **Fn + ↑**. |
| Play or stop a clip | Select a post with a video or GIF and press **V**. |

Switching tabs stops the current video or GIF. Repeating the shortcut for the active tab leaves playback and your position alone. You’ll keep seeing your current feed until Zitter verifies the new tab and receives posts for your account.

Zitter usually reuses the open Home page. Switching tabs usually works on that same page even after scrolling. Zitter can load Home once if a page is still loading, the original page is gone or the tab bar is missing on two consecutive checks with the window visible. Idle checks never reload Home.

### If Home looks incomplete

Keep Zitter visible and in focus for a moment. After the first posts appear, Zitter can check the same page once more for missing posts, pictures, link previews and tab labels. It checks the account, tab and order of the posts you’re already reading before adding anything. Your selection, reactions and unfinished text stay in place.

In a wide window, **What’s happening** and **Who to follow** show suggestions from Home. If either section is empty, open **Trending** or **Who to follow** to fill it in. Zitter keeps suggestions in memory and respects your muted terms. Choose a topic to search for it or a name to open a profile. **Back** takes you to your previous view.

### Open a post

Click a post’s plain text, timestamp or background to open **Post**, or use **J** or **K** to select it and **Enter** to open it. On a signed-in timeline, the selected row opens immediately. Start a reply, play media or go **Back** while the full text and replies load. Back cancels the pending check. Zitter checks the account, author and post before filling in the thread.

Zitter waits up to 15 seconds for the post. If replies are still loading, it checks the same page again. The initial read can finish while the active window is covered. Further checks pause while the window is covered or unfocused and expire after two minutes. They never reload X or scroll the page. A post outside the current list, such as a link from Notifications, can show a preview with **Back** and **Retry** instead. **Retry** checks the current page before requesting a fresh copy.

On the signed-in timeline, choose **Show more** to expand long text in place and **Show less** to collapse it. If X supplied only an excerpt, **Show more** opens the native conversation to request the full post. If the excerpt itself is long, expand it first, then select **Open full post**. Zitter can display only the text X makes available to your account.

### Links and previews

A website preview can include a headline, the link host and artwork. Select the preview for **Link details** or select the surrounding post to read replies. For shortened links, the first host is **t.co**. Any site label beside it comes from X and does not confirm the final destination. Zitter requests artwork only from X’s image servers as it scrolls into view. The preview and its address stay out of saved bookmark data.

In a post, reply or profile bio, click an **@mention** to visit the profile, a **#hashtag** or **$cashtag** to search X, or a supported X post link to open its conversation. **Back** returns to the results, post or notifications you came from. Opening a tag starts a search only when selected. If you return to a list and can’t load more results, try refreshing it.

Other supported HTTPS links show an address inside Zitter. **Copy link** copies it. Shortened links stay unresolved unless X already supplied a matching full address for the visible text. Unverified or conflicting links stay plain. Local bookmarks save the text without hidden link destinations. When you restart, only links identifiable from the saved text work offline.

### Follow a conversation

When you open a reply, Zitter shows up to eight earlier posts above it if it can verify the relationship. Select an earlier post to open it, or its author to view their profile. If the direct parent is unknown, **Earlier in this conversation** links back to the conversation you just opened the reply from. The card uses the saved screen in memory and appears only for a matching post and author. **Show previous post** appears when X identifies an earlier post outside the visible page. Zitter waits for you to select it before requesting the post. If a reply has a **Replying to @name** label, select the label to jump to that post in the current list.

**Most relevant** keeps the order supplied by X. **Most recent** and **Most liked** sort the loaded responses by the first reply in each branch. Known nested replies stay with their parent. Sorting requires no new page load. Each conversation remembers its own order when you use Back.

Write below the post or select the speech bubble on a post to open the full editor. Both editors resume the same reply during this session. Press **Esc** to collapse the inline editor, then **Continue** to resume. After restarting, find saved replies in **Drafts**. With reply access enabled, **Reply** in either editor sends your reply in one click.

Choose **Replies** in the header to jump past a long post or media. In a narrow window, use the down arrow beside **Post**. Select **Post** to return to the original post. If no replies have arrived yet, **Replies** jumps below the post and checks the open conversation. A pending check can keep using the same read. The jump keeps your reply order and never reloads the post.

Scroll to the bottom or choose **Load more replies** to continue. Each gesture checks for new rows first and can advance the current conversation by one overlapping step. Zitter waits up to six seconds for replies. **Check again** lets you retry if nothing new arrived. **End of visible replies** means the reader found a boundary such as a recommendations section. X can hide or delay replies, so the visible list may be shorter than the reply count.

If the first replies are delayed, **Load replies** checks the existing conversation. If X still hasn’t provided any, **Check replies** checks the same conversation again and **Reload post** requests a fresh copy. While the window is covered, Zitter pauses pending reads. It allows the page to finish drawing before resuming the remaining checks. Scrolling alone never reloads the post.

Click a reply to follow its conversation and use the Back arrow to return. Zitter keeps up to eight previous post and profile views in memory. For up to two minutes it can also retain one previous conversation’s scrolling position on X, sharing the same signed-in session. Returning to that post can resume paging without a new visit. Opening another conversation, switching sections, changing account access or losing the reader may release that position. Choose **Reload this view** if you need to start again from the top.

When you return to Home, Zitter reuses the original timeline and its scroll position. It releases the extra reader once navigation, playback and pending actions have settled. A cached Profile or Mentions page can keep its reader for loading older posts.

### Emoji

The Mac app uses Apple Color Emoji for supported emoji in names, posts, replies and messages. Joined emoji, flags and skin tones stay together for wrapping and shortening text. Available glyphs depend on macOS.

Select **Add emoji** in the Home composer or full editor to browse or search offline. Use **↑** and **↓** to move through the results, **Enter** to insert at the cursor or replace a selection, and **Esc** to close the picker.

### Catch up on new posts

Press **R** to refresh the active timeline. With **Settings → Check for new posts on Home** enabled, Zitter checks the loaded page once shortly after Home opens or refreshes, then about every two minutes. Zitter waits while you’re typing, searching, using another view or loading a page. After you page down, only an explicit new-post alert from X can trigger **Show posts**. Older rows never count as updates. It requires a focused window and the **As shown on X** filter. When no update button appears and the first post and author still match, Zitter can skip reading the rest of the feed. Each idle check reads at most one full snapshot, even if X is slow.

As you scroll down Home, Zitter starts loading older posts about one screen before the end. If the next batch stalls, scroll down again near the bottom to retry. You can also press **J** on the last post or use **Load older posts** or **Retry older posts** under the composer. The new rows appear below your current place.

When Zitter detects new posts, the **Z** pulses and the button changes to **Show posts**. The button stays near the top as you scroll. Select it to see new posts without losing your draft. When X provides a count, the badge shows how many posts are waiting. X can deliver them in smaller batches. Zitter checks the same account and timeline before showing them. A changed button or an unverified response leaves the current posts in place.

On Home, select **Home**, press **⌘1** or select the active timeline tab to return to the top and show any waiting posts. This clears the local search and sort without discarding your draft. With no updates waiting, returning to the top requires no page load.

### Profiles and connections

**Profile** opens your own posts. Select a post’s author to see theirs. When available, the header shows a banner, photo, bio, location, join date, website, post total and **Follows you** badge. When the total is unavailable, Zitter labels the number of loaded posts. Select the photo or banner to zoom and pan. Select a website to check the address and copy it. Use **Copy profile link**, **Draft mention** on another person’s profile or **Analytics** on your own.

- **Posts** shows the main profile timeline. **Popular** sorts the posts already loaded by interactions.
- **Replies** requests the account’s posts and replies. **Media** opens a grid of photos, videos and GIFs. Select a thumbnail to load the full post and conversation. **Likes** appears only on your own profile.
- The first visit to each of these extra tabs reads the requested X page. Switching back uses the current profile’s in-memory results. Refresh to see new activity. A restored timeline may need **Reload this view** before it can load older posts.
- Select the **Followers** or **Following** count to see people. Search and **Follows you** filter the loaded list locally. Use **J**, **K** and **Enter** to open a profile, then **Back** to return to the list. **Load more people** extends one list up to 200 accounts. Refresh a restored list to continue. X can limit visible accounts, show a narrower list or hide a tab entirely. Zitter skips suggestions and requires the requested list.

### Explore and search

**Explore** offers **For you**, **Trending** and **People**. Submit a search to X and choose **Top**, **Latest**, **People**, **Media** or **Lists**. The sliders open advanced search for words, accounts, dates, minimum likes and media. Your edits stay local until you submit the search. Choose **Load more results** to extend the page up to 160 rows. Back restores your query, tab and position. Zitter holds up to six previous result pages in memory and can reuse a recent tab for two minutes. A restored page can require **Refresh results** before paging further.

Press **/** on the timeline to filter the current view. A supported post URL opens its conversation. Searches in Bookmarks and Drafts stay local.

### Lists

Choose **Lists** in the sidebar or press **⌘0**. The directory loads on demand for the verified account. When X says the directory is empty, Zitter can show **Discover new Lists** separately using suggestions from that same page. Smart feeds remain local filters.

- Type to filter the loaded directory. Choose **Search X** to look for public lists, or select a topic under **Find lists about** on wide windows. You can also paste a full X list link and choose **Open list**.
- Select a list for its timeline. The filter searches loaded posts and authors locally. Select a name or photo to view the author, or a post to open its conversation and actions. **Relevant people** comes from the visible results. **Back** restores the saved filter and scroll position.
- Use **J** or **K** to select a row outside the search field, **Enter** to open it, **⌘F** to filter and **R** to refresh. **Load more lists** or **Load older posts** advances the current column once, up to 160 rows. A restored list may need a refresh before paging.

Lists are read-only. Zitter can miss rows that X hides or that lack a usable list link. It keeps the directory in memory and makes no background list checks. If macOS covers the window while X is still loading, bring Zitter forward to resume the same page. Requests expire after two minutes, including pauses.

### Notifications

Open **Notifications** with **⌘3**. X can mark activity as read when Zitter visits the list. The gear opens [desktop notification settings](#desktop-notifications).

- Use **All**, **Mentions**, **Reactions** or **Follows**. Mentions includes replies. Reactions includes likes and reposts. Classification is approximate, especially outside English.
- Use **⌘F** or **/** to search loaded names, handles and text in the current tab. Changing the query or tab makes no request to X. Press **Esc** to close search.
- With unread monitoring on, **New activity** appears in the header when the Home badge increases. Select it to refresh. You can keep reading and searching while the request runs. A temporary failure leaves those rows in place with **Try again**. A sign-in redirect or account change clears them.
- Choose **Load earlier notifications** for one step down the existing X page. Zitter checks for overlapping items and keeps up to 256 in memory. If X is slow, **Check this page again** reads the same section before advancing. After two minutes without a paging action, Zitter releases the page and keeps the loaded rows. Use **Refresh notifications** or **R** to start again.
- Press **J** or **K** to move through matching notifications and **Enter** to open the selection. Select a linked row to open a post or profile, then **Back** to return to your place. Rows without verified links expand locally.
- Use **… → View profile** for an identified account even if its picture is missing. Select a profile photo or choose a name in **Recent people** on wider windows to open that profile. This sidebar reuses the list and cached photos. Grouped alerts can omit the individual name and picture. Dots appear only for explicit unread markers. A missing dot can mean X gave no read status.
- When an alert identifies a single account, choose **… → Mute notifications** to hide its rows, recent people entries and detailed alerts locally. Manage up to 100 handles per account under **Settings → Desktop notifications → Muted accounts**. Use **Unmute** there even with monitoring off. Generic counts, badges and group activity can still include muted accounts. This leaves your timeline filters and X settings unchanged.
- Leaving Notifications for a different workspace clears the list, except while viewing a linked item.

### Chat

Open **Chat** or press **⌘4** to load previews. Use the eye icon to hide preview text. Zitter remembers this choice for the current local account across restarts. The setting stores no message content. Search names and filter by **Unread** without reloading X. If you only allow previews, select a long preview to expand it locally.

**Chat is locked** means X requires extra verification before it will show messages. Zitter stops when X asks for a passcode. It does not display the verification page or accept a Chat PIN. Chat permissions cannot unlock a protected inbox. Selecting Chat again while the lock is visible leaves it in place. **Check again** makes one fresh inbox request.

### Unread chat alerts

**Manage alerts** opens notification settings. With Chat monitoring enabled, Zitter can still show the unread badge from your verified Home session. If a check fails, omits Chat, or is more than two minutes old, Zitter stops showing the old count in Chat, the sidebar and the Dock. A missing badge does not mean you've read every chat.

Press **⌘F** in the inbox to search names. In an open conversation, **⌘F** searches the loaded messages locally. Use **Enter** or **↑** for an earlier match and **Shift+Enter** or **↓** for a later one. **Esc** closes search and keeps your draft in place. The copy button places a message on the system clipboard.

If you can open your inbox, choose **Chat access** to jump to the two messaging switches in Settings. The gear beside a read-only conversation opens the same settings.

With **Read full chat conversations** enabled, selecting a row loads up to 32 recent visible messages, each limited to 2,048 characters. X may mark the conversation as read. Wide windows show the inbox and conversation side by side. Use the back arrow or **Esc** to close a conversation. Closing it discards the local transcript and unsent draft. Leaving Chat also discards the previews.

### Send a message

**Allow sending chat messages** starts off and is independent of public posting. Turning off either chat permission closes Chat and disables sending. Zitter needs an existing, unlocked one-to-one conversation with a verifiable recipient, message history and editor. Group messages, new chats, attachments and PIN entry are unsupported.

1. Write up to 2,048 characters. Choose **Prepare** to share the text with X for review. X may retain this text even if you never send it.
2. Check the recipient and the exact message. **Edit** removes the prepared text from the current editor on X and returns to your local draft.
3. Choose **Send** to submit once. Zitter looks for a new outgoing message with the same sender and text, a recent timestamp, a cleared editor and no visible error. This cannot confirm that the recipient read it. If sending is unconfirmed, check the conversation before trying again. Zitter never resends automatically.

While Zitter has focus, it checks the open conversation for new messages about every six seconds. This works with read access alone. After a minute of inactivity the interval increases to 15 seconds. Live updates and the editor expire after five idle minutes. A message review expires after two minutes. Clicking an alert or reselecting Chat keeps your unsent message in place. Copy any unsent text before leaving a conversation.

### View photos

Select a photo in a post to open it inside Zitter. Double-click to zoom in or return to fit. Drag a zoomed image to pan. The plus and minus buttons adjust magnification up to 4×. Press **0** to fit, use **←** and **→** to move between photos, and press **Esc** to close.

Select **ALT** on a photo in the signed-in timeline or a conversation to read its description. In the photo viewer, **A** toggles the description. Scroll with **↑**, **↓**, **Page Up** or **Page Down** and use the copy button to copy the text. Changing photos closes the panel. Descriptions come from the loaded image on X and remain available if the picture itself cannot load. Zitter makes no extra request for the description and omits it from saved post metadata.

### Play a video

**Settings → Timeline → Autoplay GIFs** starts enabled. When you stop scrolling in the signed-in timeline, one mostly visible GIF with a recognized X preview can play on mute in a loop. Zitter uses the matching clip from the video CDN without opening another X page. Moving away, switching apps or playing another video stops the automatic clip. Press **Esc** to stop it while it remains on screen.

Select **Play** on a regular video or a GIF that did not start automatically. Zitter checks the account, author and post. If the timeline no longer has the player, Zitter can load that post once in the background. Only one clip plays at a time. Press **Esc** to stop it. Scrolling it out of view, opening a dialog, switching views or minimizing the window stops playback.

- Direct MP4 files and HLS playlists from `video.twimg.com` use the Mac player’s inline controls. Zitter asks the player to favor HLS variants up to 1,920 pixels per side when available. GIF clips loop muted on this path.
- For supported session-only streams, WebKit decodes the clip and Zitter displays frames up to 720 × 450. Zitter skips redundant frame conversions when WebKit provides frame timing. This player starts muted. Use play or pause, mute or unmute, and close. Select a point on the progress bar to seek when duration is available.

Availability depends on the source X exposes. Protected content, blocked frame access and unsupported players can leave only a still preview. Zitter does not save a video library.

### How Zitter limits page loads

Zitter reuses existing pages where possible. It does not reload Home while idle. The app can start up to six top-level X page loads in five seconds and 30 in a minute across a session. X’s own page requests, media traffic and in-page actions are outside that count.

If X returns a rate limit (HTTP 429) or a temporary server error (502–504) for a page, Zitter pauses new page loads. Repeated failures extend the wait up to 15 minutes, or longer if X supplies a later retry time. If you see a wait message, try again after the indicated delay. Zitter does not queue blocked loads for automatic replay.

## Manual actions on X

The Mac app uses your signed-in X session. No developer key or OAuth token is needed for these controls. Keep Zitter in front while you act. Each action needs a click from you. Zitter won’t queue it or retry it automatically.

### Publish a text post or reply

Enable **Post** for an original post or **Reply** for a reply. You can write and save a local draft with both switches off.

**To reply**, write below a post or use the full editor. Check the account, the original post and your text before pressing **Reply**. Keep Zitter in the foreground. That one click authorizes Zitter to open the reply field on X if needed, share your text and any attached photos, and submit once. There’s no separate confirmation step.

Zitter verifies the account, post, author and empty reply field before sharing your draft. If X disables replies or Zitter can’t verify the field, your text stays in **Drafts**. X may receive text or photos even if publication later fails.

**For an original post**, you’ll have a chance to review the text before publishing.

1. Write your post on Home and choose **Post** to review it. You can also press **N** and choose **Review** in the full editor. Both routes save your text locally. **Save draft** keeps the text on your Mac.
2. Check the account and text. **Prepare on X** shares the text with X, even if you leave without publishing.
3. Check the preview, then choose **Post** to publish. Double-clicking **Prepare on X** won’t publish anything.

### Check whether your post went through

If X confirms the post and gives Zitter its ID, choose **View post** or **View reply** to open the conversation in Zitter. The link icon copies its URL. If X confirms without a verified ID, choose **My posts** or **My replies** to load that profile tab. Checking the profile takes one page request and only happens when you select it.

**If confirmation is missing**, the post may already be live. Zitter marks the text draft **Check publication** until you acknowledge the result. The marker survives a restart when your account library is saved. Use **Check my posts** or **Check my replies** to look for the post. If you find it, delete the leftover draft. Otherwise, return to Drafts and choose **I checked · Resume editing** to edit the text. This does not send anything. Zitter never retries an unconfirmed submission automatically.

Private references stay out of submitted text. To post a public link to a specific post, use **Quote**.

### Post photos

1. Enable **Post** or **Reply**, then **Photos**, under **Settings → Access to X**. The photo switch starts off, including for existing logins. You can also grant photo access from the editor.
2. Choose the photo icon on Home or in the inline reply editor, or choose **Add photos** in the full editor. Select up to four local JPEG, PNG or WebP still images. You can also drag files into the open editor. Add a caption if you want one. Select **×** on an image to remove it.
3. Check the account, photos and caption before sending.
   - **Reply** in the full editor uploads and submits in one click. Check the original post first.
   - For an original post, choose **Review** to check the copies for X. **Prepare on X** uploads the images and any caption. Choose **Post** to publish or **Edit** to return to the local draft.

Zitter waits for matching previews before submitting either kind of post. Missing, changed or unsupported previews prevent publication. X may retain uploaded copies even if the post never appears. If confirmation fails, check your profile before trying again.

The editor accepts local files up to 24 MiB, 25 megapixels and 8,192 pixels per side. Zitter applies the image orientation, flattens transparency against white and creates a fresh JPEG up to 2,048 pixels on its longest side. The original filename and metadata stay out of the upload. Each copy must fit within 4 MiB and the batch within 12 MiB. You can attach still images to original posts and replies. The editor doesn’t support photos in quotes, video uploads or animated files.

**Closing the editor discards the photos.** Saved drafts retain text only. To keep editable artwork, create an image card and choose **Use in post** with photo uploads enabled. Zitter keeps the source card in Drafts and attaches the rendered image, including any visible signature, to a new photo draft.

### Like or unlike

Turn on **Like & unlike**, then click the heart to like a post or remove your like. There’s no confirmation dialog. The heart changes once X confirms the new state.

Zitter checks your account, the post and its author before acting. If the post has scrolled out of view on X, Zitter looks up that exact post and waits for the Like button to settle. If the result is unclear, Zitter can check the post once more without clicking again.

### Repost, undo or quote

Enable **Repost & undo** in **Settings → Access to X**. Select the repost arrows once to repost. Select the green arrows to undo. Zitter checks the account, post and current state before sending the requested action. A spinner remains in the row while Zitter checks the result. If verification fails, look under the post for details.

To quote a post, turn on **Quote** and select the **quotation marks** beside the repost arrows. The editor opens at the bottom of the column. You can leave **Repost & undo** and **Post** off. Add your comment, check the original post and press **Post** once to publish. Zitter verifies the source and appends its canonical link, `https://x.com/<author>/status/<id>`, on a new line. The comment, line break and link must fit within 280 characters. X controls whether the link appears as a quote card.

**Esc** closes the quote editor and keeps your comment in **Drafts**. Reopen it from Drafts or the same post. If X did not confirm publication, check your profile before using **I checked, it wasn’t posted**. That button restores editing and never sends a post.

### Follow or unfollow

Enable **Follow** in Settings. Open a public profile by clicking a name in **Who to follow** or a post’s byline. You can also select a post with **J** or **K** and press **U**. Opening a profile never follows anyone. Select **Follow** in the profile header once. The button changes to **Following** after X confirms. To stop following, enable **Unfollow** in Settings and select **Following → Unfollow** on the profile. If X requests another confirmation, select **Confirm** in the same row. Protected profiles, pending requests and controls Zitter cannot verify are unavailable.

### Keep local and X bookmarks separate

The bookmark button and **B** save locally outside **Bookmarks → On X**. With **Use X bookmarks** enabled, switch between **On this Mac** and **On X**. The **On X** tab reads the bookmarks X makes available. Use **Load older bookmarks** for more.

To save a post on X from another screen, open its details and choose **Bookmark on X**. Review the account and post before confirming. In **On X**, the bookmark button opens the same review for removal. Removing a bookmark from one list leaves the other alone.

The [manual controls](../unofficial-api/src/manual.rs) depend on X’s layout. A changed account or a missing or ambiguous control can block an action. If the outcome is uncertain, check X before trying again.

### Ask Grok

Grok is locked in this build. Previous access choices cannot enable it. The sidebar shows the lock, and the prompt editor and keyboard shortcuts are unavailable. See the [roadmap](../README.md#roadmap) for the checks planned before it opens.

## Local tools

- **Copy text** copies only the draft body. **Create image card** adds a card with an optional signature. Drafts and local bookmarks do not sync to X. Posting to the demo only changes fictional local data.
- Press **A** for analytics over 7 or 28 UTC days. **My posts** covers up to 500 distinct posts and replies seen during this session. **View my profile** loads profile posts. **Loaded posts** uses the current source or bookmarks. Reports exclude repost rows. Counts may be incomplete or rounded. Select a day to filter the ranked list and CSV. **Export CSV** writes unencrypted post text, IDs, handles, dates and metrics to Downloads.

## Desktop notifications

Open **Settings → Desktop notifications** while signed in. The panel shows the last Home check or retry time and separate states for **Notifications** and **Chat inbox**. **All clear** means X showed no unread activity for that channel. **Unavailable** means Zitter could not verify the current badge. A missing count, a failed check or two minutes without a fresh reading removes the affected count from the panel, sidebar and Dock. An unavailable count does not reset the alert baseline.

The panel reuses Home data. Selecting a channel opens that inbox in Zitter. Opening Notifications can mark activity as read. While a chat draft or send is pending, both shortcuts stay inactive to protect your message.

Sign in, turn on **Monitor unread activity** and choose **Activity on X**, **Chat** or both. Monitoring is off by default. You can use badges and in-app banners without granting macOS notification access.

- **In-app banners** display up to three cards while Zitter has focus. When no system alert can be sent, Zitter can hold one unread reminder per channel for up to five minutes. A count reminder waits for a fresh unread badge before its eight-second display timer starts. Press **Tab** to focus the dismiss button and **Enter** to dismiss it. The reminder clears when the count reaches zero, the corresponding inbox loads or the account changes.
- **macOS notifications** use Notification Center with permission when the window is in the background or busy, or when in-app banners are off. Sound and the Dock count also depend on your macOS settings. If macOS rejects a delivery, Zitter can show one generic in-app reminder when that option is enabled and a fresh unread badge still exists. This fallback includes no names, messages or post text.
- Turn both types of banners off for badges alone. Choose **1 hour** or **8 hours** to mute banners and sound temporarily. The pause survives a restart. **Resume** ends it early. Badge checks continue while muted. Zitter skips detailed lookups during the pause.

### Test a Mac notification

To test a system banner, use the packaged app. Choose **Allow on this Mac** in the same settings and grant access in the macOS prompt.

If access was denied, choose **Open notification settings**. In **System Settings → Notifications**, select **Zitter** and turn on **Allow Notifications**. Returning to Zitter checks the permission again. If needed, select **Check permission again** manually.

**Send test notification** checks local delivery. It also works in the offline demo. A successful test does not verify an X login or enable account monitoring.

Choose sound and the Dock count separately. **Hide counts and details in banners** keeps alerts generic. Chat alerts never open a conversation or include message text.

| Alert level | What happens |
| --- | --- |
| Unread badges | Zitter reads the existing Home sidebar about once a minute. The first reading is silent. Increases can trigger alerts. After failures the interval grows from two to 15 minutes. |
| Show names in Zitter | With in-app banners enabled, show a verified handle and action only in the active window. This works without Mac permission. It keeps post text out of the banner. |
| Show names and activity | With Mac permission, allow names and actions in system banners. When active, this setting also covers in-app names. |
| Include post text | Adds a short excerpt when available. **Names and text can appear on your lock screen.** All detail switches start off. |

Either names option can cause **X to mark activity as read**. Zitter checks Notifications to establish a silent baseline and on later badge increases, at most once every five minutes. Zitter reuses an open inbox, filters duplicate events in memory and limits each batch to three detailed alerts. A click rechecks the account and can open the exact post or a new follower’s profile inside Zitter. Exact destinations stay in memory. After a restart, a valid alert for the same account opens Notifications. During the five-minute wait or when details are unavailable, alerts can fall back to counts. Failed detail checks extend the wait from ten minutes to an hour.

Missing or capped badges, connection issues and background throttling can delay or suppress alerts. An account mismatch pauses checks. Quitting stops them. If the Home page is unavailable, open Home to resume checks.

## Check a saved session

Quit Zitter normally after reaching Home. Run one of these commands from the project root after building the [Mac bundle](../README.md#build-and-run). Each starts the app with a real session. Quit between checks.

```sh
target/release/Zitter.app/Contents/MacOS/zitter --check-home
```

**--check-home** reports account verification and whether Home supplied posts. Add **--notifications** to open the signed-in settings and check whether the panel received current Home badge data. This leaves monitoring preferences and Mac permissions unchanged. It can also report whether Home supplied a website preview or a long post with **Show more**. It can check the new-posts button and, with the corresponding permissions, the composer, photo picker and reaction controls without selecting files or pressing anything. It reports whether a video source was available and whether X supplied photo descriptions. It never prints those descriptions. If you play a clip, it can report whether the first frame appeared and whether the session player showed at least 60 different frames in its opening sample. If you open Chat, it distinguishes a verified inbox, a PIN lock and a timeout. No media, links, unread counts, message text or account details appear in these messages. It requests no test alert.

```sh
target/release/Zitter.app/Contents/MacOS/zitter --check-post
```

**--check-post** requires an existing saved account and reading permission. It opens one post with replies from the first Home page, if available. It uses the same native route as a click and leaves the post open. This is a real view on X. Status lines separately report receiving replies and displaying a reply row. No replies, likes or other actions are submitted.

```sh
target/release/Zitter.app/Contents/MacOS/zitter --check-reply
```

**--check-reply** adds one optional read to the post check. If the first page contains a suitable reply, it opens that reply and reports whether earlier posts were received and displayed. This can register a view on each of the two posts. It leaves the conversation on screen. No text, account names or IDs appear in the check output.

```sh
target/release/Zitter.app/Contents/MacOS/zitter --check-profile
```

**--check-profile** opens your own profile once after Home verifies the saved login and read permission. The check reports whether posts and both relationship counts arrived. It leaves the profile open without loading any extra tabs or recording names, counts or post text.

```sh
target/release/Zitter.app/Contents/MacOS/zitter --check-session
```

**--check-session** also opens desktop notification settings after verification. If macOS authorizes delivery, the check can request one silent local test. It cannot grant permission or turn on account monitoring. None of these checks change your existing alert preferences.

Lines beginning with `Zitter check` contain status information only. They omit account identifiers, URLs, credentials, post or message text and unread counts. A sign-in prompt means the session did not resume automatically.

## Storage and privacy

WebKit manages its session separately from the Rust library. New saved logins use a named website data store on macOS 14 and later. Earlier supported versions use the app’s default WebKit store. A private session uses an in-memory store. Zitter does not copy login cookies or passwords into its library.

Zitter stores **unencrypted JSON** under `~/Library/Application Support/dev.zitter.Zitter/` by default. `ZITTER_DATA_DIR` changes the library location only.

| File or session | Persistence |
| --- | --- |
| `login.json` | Stores profile and library identifiers, the account binding, script permissions and cleanup state. Removed after sign-out cleanup. |
| `account-<id>.json` | When X supplies a numeric ID, local drafts, bookmarks and settings can persist even with a private web session. Signing in with that ID can reopen them. |
| `profile-<uuid>.json` | A saved login identified by handle alone gets a separate library. The file remains on disk after sign-out, but Zitter loses the association needed to reopen it. |
| Private session with only a handle | The temporary library disappears when you sign out or quit. |

Zitter keeps timeline posts, X bookmark lists, and personal chat text in memory. Local bookmarks, drafts, exports, clipboard history and Notification Center can retain content. **Prepare on X** for an original post and **Reply** in a reply editor share the text and any attached photos with X. **Prepare** in Chat shares the message with X. WebKit can retain website data separately. Displaying media can contact `pbs.twimg.com` and `video.twimg.com`. Keep private files and screenshots out of bug reports.

## Demo, local reading list and public feeds

**Explore the offline demo** uses fictional content in `demo.json`. Its account menu includes **Local reading list** for existing local drafts and bookmarks in `browser.json`. This shared library is separate from a verified X account.

On Mac, **Paste posts** reads only the selection or links you explicitly paste, up to 50 posts and 1 MiB per paste. Pasted text can be incomplete. A link alone creates a link entry. Missing dates use import time. Bookmark an entry to retain it. **Load feeds** can refresh public posts from handles saved with this list.

The account menu also offers public feeds. Choose **FxTwitter · No key**, enter up to eight public handles and choose **Load live feeds**. FxTwitter receives those handles or a requested public post ID. Public results can lag, omit counts or return only the original post. The first handle sets the public Profile and Mentions views. This leaves your follows on X unchanged.

The public reader uses `reader.json` for its local library and public cache. An optional TwitterAPI.io key stays in memory during a session. Requests to that provider can use [paid credits](https://twitterapi.io/pricing). Public post links still use FxTwitter.
