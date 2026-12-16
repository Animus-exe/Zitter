// Only inspect structural indicators. A post, quoted card, action toolbar,
// profile name, or the blue tint of a row cannot establish read state.
const signalSelector = '[data-unread],[data-is-unread],[data-read],[data-is-read],[data-notification-type],[data-notification-status],' +
  '[aria-label],[aria-labelledby],[data-testid],svg,[role="status"]';
const iconKind = token => {
  const name = normalized(token).replace('’',"'").replace(/[-_ ]+/g,'')
    .replace(/^(?:notification|activity)(?:icon)?/,'').replace(/^icon/,'').replace(/icon$/,'');
  if (/^(?:follow|followed|newfollower|follower|seguir|abonnement|folgen|フォロー|팔로우|关注|關注|متابعة)$/u.test(name)) return 'Follow';
  if (/^(?:like|liked|favorite|heart|megusta|j'aime|gefälltmir|curtida|いいね|좋아요|赞|讚|إعجاب)$/u.test(name)) return 'Like';
  if (/^(?:retweet|repost|reposted|repostear|reposter|reposten|リポスト|재게시|转发|轉發|إعادةالنشر)$/u.test(name)) return 'Repost';
  if (/^(?:reply|replied|respuesta|réponse|antwort|返信|답글|回复|回覆|رد)$/u.test(name)) return 'Reply';
  if (/^(?:mention|mentioned|mención|erwähnung|メンション|멘션|提及|إشارة)$/u.test(name)) return 'Mention';
};
const indicators = (shell,row,own,content) => {
  const states = new Set(), events = new Set();
  for (const el of new Set([shell,row,...shell.querySelectorAll(signalSelector)])) {
    if (el !== shell && el !== row) {
      if (content?.contains(el) ||
          el.closest('a,button,[role="button"],[role="group"],time,[data-testid="User-Name"],[data-testid="replyingTo"]')) continue;
      if (row.contains(el) ? !own(el) :
          !visible(el) || el.closest(card) !== shell || el.closest(outside + ',[data-testid="quoteTweet" i],div[role="link"]')) continue;
    }
    for (const [key,positive] of [['unread',true],['isUnread',true],['read',false],['isRead',false]]) {
      const value = el.dataset[key];
      if (value === 'true' || value === 'false') states.add((value === 'true') === positive);
    }
    const code = normalized(el.dataset.testid).replace(/[-_ ]+/g,'');
    const state = normalized(el.dataset.notificationStatus || (el === row || el === shell ? el.dataset.state : ''));
    if (state === 'read' || state === 'unread') states.add(state === 'unread');
    if (/^(?:notification)?(?:unread|unreadnotification|newnotification)(?:indicator|badge|dot)?$/.test(code)) states.add(true);
    if (/^(?:notificationread|readnotification)(?:indicator|badge)?$/.test(code)) states.add(false);
    const icon = el.matches('svg,[role="img"],img');
    const labels = [el.getAttribute('aria-label')];
    if (el.matches('[role="status"]')) labels.push(el.innerText);
    if (icon) {
      labels.push(el.querySelector('title')?.textContent);
      const ref = document.getElementById(el.getAttribute('aria-labelledby') || '');
      if (ref && (el.contains(ref) || row.contains(ref) && own(ref) && !content?.contains(ref))) labels.push(ref.textContent);
    }
    for (const text of labels.map(normalized)) {
      if (/^(?:unread(?: notification)?|new notification|notificación sin leer|sin leer|no leído|non lu[e]?|ungelesen|não lida|未読|未读|未讀|읽지 않음|غير مقروءة)$/u.test(text)) states.add(true);
      if (/^(?:read(?: notification)?|leíd[oa]|lu[e]?|gelesen|lida|既読|已读|已讀|읽음|مقروءة)$/u.test(text)) states.add(false);
      const kind = icon && iconKind(text);
      if (kind) events.add(kind);
    }
    for (const token of [code,el.dataset.notificationType]) {
      const kind = iconKind(token);
      if (kind) events.add(kind);
    }
  }
  return {
    unread: states.size === 1 ? states.values().next().value : null,
    event: events.size === 1 ? events.values().next().value : events.size ? 'Other' : null
  };
};
