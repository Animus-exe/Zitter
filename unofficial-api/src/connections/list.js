// The URL can change before the previous profile's list is replaced.
// Require independent evidence of both the requested profile and list.
const requested = profile.toLowerCase();
const normalize = text => (text || '').normalize('NFKC').trim().toLowerCase()
  .replace(/[\u061c\u200e\u200f\u2066-\u2069]/gu,'').replace(/\s+/gu,' ');
const local = a => a.origin === location.origin && !a.username && !a.password;
const article = 'article,[role="article"],[data-testid="tweet"]';
const cells = '[data-testid="UserCell"],[role="listitem"],li,div[role="button"],div[role="link"],[data-testid="cellInnerDiv"]';
const outside = article + ',[data-testid="placementTracking"],[data-testid="promotedTweet"],' +
  '[data-testid="AdBehaviorWrapper"],[data-promoted="true"],[role="menu"],[role="dialog"]';
const before = (a,b) => !!(a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING);
const navigation = el => !!viewport(el) && !el.closest(outside + ',aside,blockquote,form,[role="complementary"],' +
  '[data-testid="sidebarColumn"],[data-testid="UserCell"],[role="listitem"]');
const tabs = all(main,'a[href]').filter(el => navigation(el) &&
  (el.closest('[role="tablist"],[role="tab"],nav,[role="navigation"]') || el.matches('[aria-current],[aria-selected]')) &&
  /^\/\w{1,15}\/(?:followers|following|verified_followers|followers_you_follow)$/.test(el.pathname));
if (tabs.some(el => !local(el) || el.pathname.split('/')[1].toLowerCase() !== requested)) return 'null';
const activeTabs = all(main,'[role="tab"][aria-selected="true"],[role="tab"][aria-current="page"],[role="tab"][aria-current="true"]').filter(navigation);
const selected = tabs.filter(el => el.closest('[aria-selected="true"],[aria-current="page"],[aria-current="true"]') ||
  activeTabs.some(tab => el.contains(tab)));
const requestedTab = el => !el.search && !el.hash && el.pathname.toLowerCase() === path.toLowerCase();
if (activeTabs.length > 1 || activeTabs.some(tab => !selected.some(el => tab.contains(el) || el.contains(tab))) ||
    selected.length > 1 || selected.length && !requestedTab(selected[0]) ||
    tabs.some(el => requestedTab(el) && el.closest('[aria-selected="false"]'))) return 'null';

const headings = all(main,'header,h1,h2,[role="heading"],[data-testid="UserName"]').filter(el =>
  visible(el) && !el.closest(cells + ',' + outside));
const lines = el => label(el,1200).split(/\n+/).map(s => s.trim()).filter(Boolean);
const owners = new Set(headings.flatMap(lines).filter(s => /^@\w{1,15}$/.test(s))
  .map(s => s.slice(1).toLowerCase()));
if (owners.size > 1 || owners.size && !owners.has(requested)) return 'null';

const suggestions = /^(?:who to follow|you might like|suggested (?:accounts|for you)|suggestions|people you may know|more suggestions|recommended for you|a quién seguir|vous aimerez peut-être|suggestions de comptes|wem folgen|おすすめユーザー|추천 사용자|推荐关注|推薦跟隨)$/u;
const prefix = /^(?:timeline|cronología|cronologia|fil|zeitachse|tijdlijn|タイムライン|타임라인|时间线|時間軸|الخط الزمني)\s*:\s*/u;
const headingKind = text => {
  const name = text.replace(prefix,'');
  if (/^(?:followers|seguidores|abonnés|follower|volgers|フォロワー|팔로워|粉丝|跟隨者|المتابعون)$/u.test(name)) return 'followers';
  if (/^(?:following|siguiendo|abonnements|folge ich|seguindo|seguiti|volgend|フォロー中|フォロー|팔로잉|正在关注|正在跟隨|يتابع)$/u.test(name)) return 'following';
};
const zones = all(main,'section,[role="region"],[role="feed"],[role="list"],div[aria-label]').filter(el =>
  visible(el) && !el.closest(outside + ',' + cells));
const nameOf = el => {
  const heading = document.getElementById(el.getAttribute('aria-labelledby') || '');
  return normalize(el.getAttribute('aria-label') || (heading && main.contains(heading) &&
    !heading.closest(cells + ',' + outside) && label(heading)));
};
const names = new Map(zones.map(el => [el,nameOf(el)]));
const lists = zones.filter(el => headingKind(names.get(el)) === kind);
const named = lists.filter(el => !lists.some(other => other !== el && el.contains(other)));
if (named.length > 1 || zones.some(el => headingKind(names.get(el)) && headingKind(names.get(el)) !== kind)) return 'null';
if (!selected.length && (!named.length || !owners.has(requested) && !tabs.some(requestedTab))) return 'null';
const area = named[0] || main;
const blocked = el => {
  if (el.closest(outside)) return true;
  for (let p = el; p && p !== area; p = p.parentElement) {
    const name = names.get(p);
    if (name && (suggestions.test(name.replace(prefix,'')) ||
        prefix.test(name) && headingKind(name) !== kind ||
        p.matches('section,[role="region"],[role="feed"]') && headingKind(name) !== kind)) return true;
  }
  return false;
};
const system = el => visible(el) && !el.closest(cells + ',' + outside) && !blocked(el);
const failed = all(area,'[role="alert"],[data-testid="error-detail"]').some(system);
const loading = !!area.closest('[aria-busy="true"]') ||
  all(area,'[aria-busy="true"],[role="progressbar"],progress').some(system);
// A recommendations heading is a hard boundary even if it has scrolled
// above the viewport. Never treat its cards as more connections.
const boundary = all(area,'h1,h2,h3,[role="heading"],span').find(el =>
  !el.closest(cells + ',' + outside + ',[hidden],[aria-hidden="true"],[inert]') &&
  suggestions.test(normalize(el.innerText)) && el.getBoundingClientRect().height > 0 &&
  el.getBoundingClientRect().top < Math.min(viewport(area)?.bottom || innerHeight,innerHeight));
const bioSelector = '[data-testid="UserDescription"],[data-testid="UserBio"],div[lang],p';
const badge = /^(?:follows you|te sigue|vous suit|folgt dir|segue você|ti segue|フォローされています|나를 팔로우합니다|关注了你|يتابعك)$/u;
const rows = [], nodes = [], seen = new Set();
for (const row of all(area,cells)) {
  if (rows.length >= 32 || boundary && before(boundary,row)) break;
  if (!visible(row) || blocked(row) || nodes.some(node => node.contains(row)) ||
      row.parentElement.closest('[data-testid="UserCell"]') ||
      row.querySelector('[data-testid="UserCell"]') || row.querySelector(article)) continue;
  const own = el => {
    const control = el.closest('button,[role="button"],[role="menuitem"]');
    return visible(el) && !blocked(el) && (control === row || !row.contains(control));
  };
  const bio = all(row,bioSelector).find(el => own(el) && !el.closest('a[href]'));
  const header = el => own(el) && !bio?.contains(el);
  const anchors = all(row,'a[href]').filter(a => header(a) && local(a) &&
    !a.search && !a.hash && /^\/\w{1,15}\/?$/.test(a.pathname));
  const handles = new Set(anchors.map(a => a.pathname.split('/')[1].toLowerCase()));
  if (handles.size !== 1) continue;
  const who = anchors[0].pathname.split('/')[1], key = who.toLowerCase();
  if (reservedRoute.test(who) || key === requested || seen.has(key)) continue;
  const parts = lines(row);
  const tag = '@' + key;
  const firstTag = parts.find(s => /^@\w{1,15}$/.test(s));
  if (firstTag && firstTag.toLowerCase() !== tag) continue;
  const index = parts.findIndex(s => s.toLowerCase() === tag);
  const literal = all(row,'span,div,a').find(el => header(el) && label(el).toLowerCase() === tag);
  if (!literal && (index < 0 || bio)) continue;
  if (!named.length && !row.matches('[data-testid="UserCell"]') &&
      !row.closest('[role="list"],[role="feed"],section,ul,ol')) continue;
  if (all(row,'span,[aria-label]').some(el => header(el) && !el.closest('a[href]') &&
      /^(?:promoted|ad|sponsored|anuncio|publicité|anzeige|広告|광고|广告|إعلان)$/u.test(normalize(el.getAttribute('aria-label') || el.innerText)))) continue;
  const title = anchors.flatMap(lines).find(s => s && !s.startsWith('@') && !badge.test(normalize(s))) ||
    (index > 0 && !parts[0].startsWith('@') ? parts[0] : who);
  const follows_you = all(row,'[data-testid="userFollowIndicator" i],span,[aria-label]').some(el =>
    header(el) && !el.closest('a[href]') && (el.matches('[data-testid="userFollowIndicator" i]') ||
    badge.test(normalize(el.getAttribute('aria-label') || el.innerText))));
  const verified = all(row,'[data-testid="icon-verified"],svg[aria-label="Verified account" i]').some(el =>
    header(el) && (anchors.some(a => a.contains(el)) || literal && before(el,literal)));
  const preview = all(row,'img[src^="https://pbs.twimg.com/profile_images/"]').find(img => {
    if (!header(img)) return false;
    const a = img.closest('a[href]');
    if (a) return anchors.includes(a);
    const box = img.closest('[data-testid^="UserAvatar-Container-"]');
    return box && box.dataset.testid.toLowerCase() === 'useravatar-container-' + key;
  });
  const src = preview?.currentSrc || preview?.src || '';
  const avatar = src.length <= 2048 &&
    /^https:\/\/pbs\.twimg\.com\/profile_images\/[1-9]\d{0,19}\/[\w.-]+(?:\?(?:name|format)=\w+(?:&(?:name|format)=\w+)*)?$/.test(src) ? src : null;
  const description = bio ? label(bio,512) : index < 0 ? '' :
    parts.slice(index+1).filter(s => !badge.test(normalize(s)) &&
      !/^(?:follow|following|unfollow|pending|requested)$/i.test(s)).join(' ');
  rows.push({handle:who,name:Array.from(title).slice(0,128).join(''),
    bio:Array.from(description).slice(0,512).join('') || null,avatar,verified,follows_you});
  nodes.push(row);
  seen.add(key);
}
const empty = !rows.length && (all(area,'[data-testid="emptyState"],[data-testid="empty_state_header_text"]').some(system) ||
  all(area,'h1,h2,[role="heading"],[role="status"]').some(el => system(el) &&
    /^(?:no followers(?: yet)?|not following anyone(?: yet)?|(?:you|@\w{1,15}) (?:aren['’]t|isn['’]t|don['’]t|doesn['’]t) (?:follow|following|have) (?:anyone|any followers)(?: yet)?)[.!]?$/i.test(label(el))));
