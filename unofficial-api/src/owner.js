// Shared by the account reader, notification list and Home badges. The
// caller guards its own route before looking for an account.
const reservedRoute = /^(?:i|home|login|logout|signup|signin|signout|auth|oauth|oauth2|password|account|settings|messages|notifications|compose|intent|search|explore|bookmarks|lists|help|privacy|tos)$/i;
const identifyOwner = () => {
  if (window.top !== window || location.origin !== 'https://x.com') return null;
  const shell = node => {
    if (!node || node.closest('article,main,[role="main"],[role="dialog"],[data-testid="primaryColumn"],[data-testid="sidebarColumn"],[hidden],[inert],[aria-hidden="true"]')) return false;
    const r = node.getBoundingClientRect();
    if (r.width <= 0 || r.height <= 0 || r.right <= 0 || r.bottom <= 0 ||
        r.top >= innerHeight || r.left >= innerWidth) return false;
    for (let el = node; el; el = el.parentElement) {
      const s = getComputedStyle(el);
      if (s.display === 'none' || s.visibility !== 'visible' || s.opacity === '0') return false;
    }
    return true;
  };
  const controls = key => Array.from(document.querySelectorAll('[data-testid="' + key + '"]')).filter(shell);
  const link = el => el.closest('a[href]') || el.querySelector('a[href]');
  const local = a => shell(a) && a.origin === location.origin && !a.username && !a.password;
  const navSelector = 'nav,[role="navigation"]';
  const profiles = controls('AppTabBar_Profile_Link');
  const switchers = controls('SideNav_AccountSwitcher_Button');
  if (profiles.length > 1 || switchers.length > 1) return null;
  let nav = null;
  const names = [];
  if (profiles.length) {
    const a = link(profiles[0]);
    const match = local(a) && a.pathname.match(/^\/([a-z0-9_]{1,15})\/?$/i);
    if (!match) return null;
    names.push(match[1]);
    nav = a.closest(navSelector);
  }

  // In compact layouts Profile can be in the overflow menu. Only trust an
  // active account switcher next to the site's navigation. Never infer the
  // account from a post, a profile being visited, or a display name alone.
  let user = switchers[0] || null;
  if (!profiles.length) {
    // Production X may omit testing attributes. Only trust a visible primary
    // navigation outside posts and suggestions. Never infer an account from
    // a username-shaped link alone.
    const homes = Array.from(document.querySelectorAll('a[href="/home"]')).filter(a =>
      local(a) && a.closest(navSelector) && (a.matches('[data-testid="AppTabBar_Home_Link"]') ||
      a.closest(navSelector).querySelector('a[href="/notifications"]')));
    if (homes.length !== 1) return null;
    nav = homes[0].closest(navSelector);
    const entries = Array.from(nav.querySelectorAll('a[href]')).filter(a =>
      local(a) && a.closest(navSelector) === nav);
    const profilesByLabel = entries.filter(a =>
      [a.getAttribute('aria-label'), a.getAttribute('title'), a.innerText].some(str =>
        str && /^(profile|perfil|profil|profilo|プロフィール|个人资料|個人資料|프로필|профиль|الملف الشخصي)$/iu.test(str.trim())));
    if (profilesByLabel.length > 1) return null;
    if (profilesByLabel.length === 1 && entries.some(a => a.pathname === '/notifications')) {
      const match = profilesByLabel[0].pathname.match(/^\/([a-z0-9_]{1,15})\/?$/i);
      if (!match || reservedRoute.test(match[1])) return null;
      names.push(match[1]);
    }
    if (!user) {
      const root = nav.closest('header,[role="banner"]') || nav.parentElement;
      const menu = Array.from(root?.querySelectorAll('button,[role="button"]') || []).filter(el =>
        shell(el) && (/account (menu|switcher)/i.test(el.getAttribute('aria-label') || '') ||
         el.matches('[aria-haspopup="menu"]') && /\n@[a-z0-9_]{1,15}$/i.test(el.innerText.trim())));
      if (menu.length === 1) user = menu[0];
    }
    if (!names.length && !user) return null;
  }
  if (user) {
    for (const avatar of user.querySelectorAll('[data-testid^="UserAvatar-Container-"]')) {
      if (!shell(avatar)) continue;
      const match = avatar.dataset.testid.match(/^UserAvatar-Container-([a-z0-9_]{1,15})$/i);
      if (match && !/^(?:undefined|null|unknown)$/i.test(match[1])) names.push(match[1]);
    }
    const lines = user.innerText.trim().split(/\n+/);
    const last = lines[lines.length - 1].trim().match(/^@([a-z0-9_]{1,15})$/i);
    if (last && lines.length > 1) names.push(last[1]);
  }
  if (!names.length || names.some(n => n.toLowerCase() !== names[0].toLowerCase())) return null;
  if (reservedRoute.test(names[0])) return null;
  return {handle: names[0], user, nav, shell};
};
