// Only included for a photo review. The picker can be hidden behind a
// toolbar button. It must belong to this composer and explicitly accept JPEG.
const mediaBoxes = '[data-testid="attachments"],[aria-label="Attachments" i]';
const removePhoto = '[aria-label^="Remove media" i],[aria-label^="Remove photo" i],[aria-label^="Remove image" i],[aria-label^="Remove attachment" i],[data-testid="removeMedia"]';
const pickers = (area, form) => {
  const inputs = new Set(area.querySelectorAll('input[type="file"]'));
  if (form) for (const el of form.elements) if (el.matches('input[type="file"]')) inputs.add(el);
  return Array.from(inputs);
};
const photoInput = (area, form, count, parent) => {
  if (typeof DataTransfer !== 'function' || typeof WeakRef !== 'function' ||
      typeof File !== 'function' || area.querySelector(removePhoto)) return null;
  const inputs = pickers(area, form);
  if (inputs.length !== 1) return null;
  const input = inputs[0];
  if (!area.contains(input) || input.form !== form || !input.isConnected || !enabled(input) ||
      input.files?.length !== 0 || count > 1 && !input.multiple ||
      input.matches('[capture],[webkitdirectory],[directory]') ||
      input.closest(articleSelector) !== parent || input.closest('aside,nav,[role="search"],[role="menu"],[contenteditable]')) return null;
  const accepts = input.accept.split(',').some(type =>
    /^(image\/(?:jpeg|jpg|\*)|\.jpe?g)$/i.test(type.trim()));
  return accepts ? input : null;
};
