// Only invoked by the two explicit native editing commands. Recheck the
// entire target after focusing. A focus listener can replace the form.
const {editor} = state;
const nodes = new WeakSet(state.nodes);
const intact = value => {
  const view = scan();
  return typeof view !== 'string' && view.nodes.every(el => nodes.has(el)) && view.value() === value;
};
editor.focus({preventScroll:true});
if (document.activeElement !== editor || !intact(preparing ? '' : text)) return 'changed';
if (preparing) {
  if (!document.execCommand('insertText',false,text) || !intact(text)) return 'changed';
  globalThis[key] = {binding, nodes, pressed:false};
  return 'prepared';
}
// Never issue a general select-all or erase a replacement editor.
if (state.plain) {
  editor.setSelectionRange(0,text.length);
  if (editor.selectionStart !== 0 || editor.selectionEnd !== text.length) return 'changed';
} else {
  const range = document.createRange();
  range.selectNodeContents(editor);
  const selection = window.getSelection();
  if (!selection) return 'changed';
  selection.removeAllRanges();
  selection.addRange(range);
  if (selection.rangeCount !== 1 || selection.isCollapsed ||
      !editor.contains(selection.anchorNode) || !editor.contains(selection.focusNode)) return 'changed';
}
if (document.activeElement !== editor || !intact(text) ||
    !document.execCommand('delete',false,null) || !intact('')) return 'changed';
delete globalThis[key];
return 'cleared';
