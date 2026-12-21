// Fills the sign-in form with what's in `user`, `password` and `code`, if the page is still the one
// it's meant for. Says which it filled, and never what with.
if (location.origin !== origin) return { moved: true };

const put = (box, text) => {
  box.focus();
  box.value = text;
  // What the page's own script listens for, or it would think the box still empty.
  box.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertText' }));
  box.dispatchEvent(new Event('change', { bubbles: true }));
  return true;
};

const found = form();
const did = { user: false, password: false, code: false };
if (found.user && user) did.user = put(found.user, user);
if (found.password && password) did.password = put(found.password, password);
if (found.code && code) {
  if (found.digits.length === code.length) found.digits.forEach((box, at) => put(box, code[at]));
  else put(found.code, code);
  did.code = true;
}
return did;
