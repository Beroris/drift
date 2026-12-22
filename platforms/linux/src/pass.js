// Finding the boxes of a sign-in form. It runs in Drift's own world in a page's main frame, ahead
// of what's done with them: see onepassword.rs. A website can't reach anything here.

/** Every box to type in, those inside open shadow roots included. */
const boxes = (root = document) => {
  const found = [];
  for (const each of root.querySelectorAll('*')) {
    if (each instanceof HTMLInputElement) found.push(each);
    if (each.shadowRoot) found.push(...boxes(each.shadowRoot));
  }
  return found;
};

const seen = (box) => {
  const { width, height } = box.getBoundingClientRect();
  return width > 8 && height > 8 && !box.disabled && !box.readOnly && !box.closest('[aria-hidden="true"]') && box.checkVisibility({ opacityProperty: true, visibilityProperty: true });
};

const about = (box) => [box.name, box.id, box.placeholder, box.getAttribute('aria-label'), ...[...(box.labels ?? [])].map((label) => label.textContent)].join(' ').slice(0, 400);

/** What a box is for: 'password', 'code' for a one-time code, 'user', 'maybe' for one that's only
 *  a user name with a password beside it, or '' for anything else. */
const use = (box) => {
  const hint = box.autocomplete.toLowerCase();
  const words = about(box);
  if (/\bcc-|new-password/.test(hint)) return '';
  if (/one-time-code/.test(hint)) return 'code';
  if (['text', 'tel', 'number', 'password'].includes(box.type) && /one.?time|\b(otp|totp|2fa|mfa)|two.?factor|(verif\w*|authenticat\w*|login|6.digit).?code/i.test(words)) return 'code';
  if (box.type === 'password') return 'password';
  if (!['text', 'email', 'tel'].includes(box.type) || box.type === 'search' || /search|coupon|promo/i.test(words)) return '';
  if (/\b(username|webauthn)\b/.test(hint) || /user.?(name|id)|log.?in|sign.?in|identifier|account.?(name|id)/i.test(words)) return 'user';
  if (box.type === 'email' || /email/.test(hint) || /e-?mail/i.test(words)) return /log-?in|sign-?in|auth|sso|session|account/i.test(`${location.hostname}${location.pathname} ${box.form?.getAttribute('action') ?? ''} ${box.form?.id ?? ''} ${box.form?.className ?? ''}`) ? 'user' : 'maybe';
  return 'maybe';
};

/** The boxes to fill: the form the keyboard is in comes first. */
const form = () => {
  const all = boxes().filter(seen).map((box) => ({ box, use: use(box) })).filter((each) => each.use);
  let active = document.activeElement;
  while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
  const here = active instanceof HTMLInputElement ? active.form : null;
  const of = (kind) => all.filter((each) => each.use === kind).map((each) => each.box);
  const first = (list) => list.find((box) => box === active) ?? list.find((box) => here && box.form === here) ?? list[0] ?? null;
  const passwords = of('password');
  const current = passwords.filter((box) => /current-password/.test(box.autocomplete));
  const password = first(current.length ? current : passwords);
  const code = first(of('code'));
  let user = null;
  if (password) {
    // The last one before the password, in the same form.
    const before = all.filter((each) => (each.use === 'user' || each.use === 'maybe') && each.box.form === password.form && each.box.compareDocumentPosition(password) & Node.DOCUMENT_POSITION_FOLLOWING);
    user = (before.findLast((each) => each.use === 'user') ?? before.at(-1))?.box ?? null;
  } else {
    user = first(of('user'));
  }
  // A code typed one digit to a box.
  const digits = code && code.maxLength === 1 ? all.map((each) => each.box).filter((box) => box.maxLength === 1 && box.form === code.form) : [];
  const split = code ? digits : all.map((each) => each.box).filter((box) => box === active || (active instanceof HTMLInputElement && box.form === active.form)).filter((box) => box.maxLength === 1);
  return { user, password, code: code ?? (split.length >= 4 ? split[0] : null), digits: split.length >= 4 ? split : [] };
};
