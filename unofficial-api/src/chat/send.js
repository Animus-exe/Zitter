// Private review metadata lives only in the current isolated WebKit world.
// Neither draft text nor the transcript is retained by the review.
const key = Symbol.for('dev.zitter.manualMessage');
const previous = globalThis[key];
const state = scan();
if (typeof state === 'string') return state;
const {step, binding, text} = request;
if (step === 'inspect') return !previous && state.value() === '' ? 'ready' : 'ambiguous';
const preparing = step === 'prepare';
const checking = step === 'check';
if (preparing) {
  if (previous || state.value() !== '') return 'ambiguous';
} else {
  if (!previous || previous.pressed !== checking) return checking ? 'pending' : 'changed';
  if (previous.binding !== binding || !state.nodes.every(el => previous.nodes.has(el))) return 'changed';
  if (checking ? state.value() !== '' : state.value() !== text) return checking ? 'pending' : 'changed';
}
