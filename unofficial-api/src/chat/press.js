if (!state.enabled) return 'ambiguous';
// Include unmounted-from-view rows still in the document and every message
// identity already in this log. A recycled node or ID is never fresh proof.
previous.entries = new WeakSet(state.log.querySelectorAll(state.entrySelector));
previous.ids = new Set();
previous.highest = 0n;
for (const entry of state.log.querySelectorAll('[data-message-id]')) {
  const id = entry.dataset.messageId;
  previous.ids.add(id);
  if (/^[1-9]\d{0,19}$/.test(id) && BigInt(id) > previous.highest) previous.highest = BigInt(id);
}
previous.started = Date.now();
// Consume the review before invoking the one permitted submit control.
previous.pressed = true;
state.button.click();
return 'pressed';
