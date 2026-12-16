const previewImages = area => Array.from(area.querySelectorAll('img')).filter(img =>
  !!img.closest(mediaBoxes) || !(editor?.contains(img) && emojiText(img)) &&
    !img.src.startsWith('https://pbs.twimg.com/profile_images/'));
const previewSource = image => image.currentSrc || image.src;
// Compare the decoded bytes once before approval. Small strips bound the
// scratch space even for four full-size images. Security errors fail closed.
const samePhoto = (source, image) => {
  const src = previewSource(image);
  if (src === source.src) return true;
  if (!/^blob:https:\/\/x\.com\/[a-zA-Z0-9_-]{1,256}$/.test(src)) return false;
  const w = source.naturalWidth, h = source.naturalHeight;
  if (!w || !h || w > 2048 || h > 2048 || w !== image.naturalWidth || h !== image.naturalHeight) return false;
  const scratch = document.createElement('canvas');
  scratch.width = w;
  scratch.height = Math.min(64,h);
  const context = scratch.getContext('2d', {willReadFrequently:true});
  for (let y = 0; y < h; y += scratch.height) {
    const height = Math.min(scratch.height,h-y);
    const pixels = img => {
      context.clearRect(0,0,w,height);
      context.drawImage(img,0,y,w,height,0,0,w,height);
      return new Uint32Array(context.getImageData(0,0,w,height).data.buffer);
    };
    const a = pixels(source), b = pixels(image);
    for (let i = 0; i < a.length; i++) if (a[i] !== b[i]) return false;
  }
  return true;
};
const photoStatus = (review, area, form, edit, submit, sending) => {
  const state = review.media;
  const count = state.files.length;
  const pending = sending || state.ready ? 'mismatch' : 'pending';
  if (!review.nodes.has(submit) || sending && !state.ready ||
      unsafeEditor(edit) ||
      area.querySelector(articleSelector + ',' + quoteSelector +
        ',canvas,iframe,object,embed,video,audio,[data-testid="pollCreator"],[data-testid="scheduledIndicator"],[aria-invalid="true"]') ||
      findAll(area,'[role="alert"]').some(el => el.innerText.trim())) return 'mismatch';
  const inputs = pickers(area,form);
  if (inputs.length > 1) return 'mismatch';
  const picker = inputs[0];
  if (picker && (!area.contains(picker) || picker.form !== form)) return 'mismatch';
  // X may clear its picker after handling the change. If anything is still
  // selected, it must be the very same File objects in the very same order.
  if (picker?.files.length && (!review.nodes.has(picker) || picker.files.length !== count ||
      Array.from(picker.files).some((file,i) => state.files[i].deref() !== file))) return 'mismatch';
  const images = previewImages(area);
  const boxes = Array.from(area.querySelectorAll(mediaBoxes));
  const removers = findAll(area,removePhoto);
  if (images.length > count || removers.length > count ||
      boxes.some(box => !boxes[0].contains(box)) ||
      boxes.length && images.some(image => !boxes[0].contains(image))) return 'mismatch';
  if (area.matches('[aria-busy="true"]') || findAll(area,'progress,[role="progressbar"],[aria-busy="true"]').length ||
      !enabled(submit) || getComputedStyle(submit).pointerEvents === 'none' ||
      images.length < count) return pending;
  if (!boxes.length && removers.length !== count) return 'mismatch';
  for (const [i,img] of images.entries()) {
    if (!img.complete || !visible(img)) return pending;
    if (!img.naturalWidth || img.srcset || img.src !== previewSource(img)) return 'mismatch';
    if (state.ready) {
      if (state.ready[i].node.deref() !== img || state.ready[i].src !== previewSource(img)) return 'mismatch';
    } else {
      const source = state.expected[i];
      if (!source.complete) return pending;
      try {
        if (!samePhoto(source,img)) return 'mismatch';
      } catch {
        return 'mismatch';
      }
    }
  }
  if (!state.ready) {
    // Read-only verification records identities in this private review. No
    // page control is changed and later reads never need to decode again.
    state.ready = images.map(img => ({node:new WeakRef(img), src:previewSource(img)}));
    state.expected = null;
  }
  return 'prepared';
};
const photosCleared = (review, edit) => {
  const state = review.media;
  if (!state.ready || edit && !review.nodes.has(edit) ||
      state.ready.some(entry => entry.node.deref()?.isConnected)) return false;
  const area = state.scope.deref();
  return !area?.isConnected || !previewImages(area).length &&
    !area.querySelector(removePhoto) && !pickers(area, area.closest('form')).some(el => el.files?.length);
};
const publishedPhotos = (row,meta,caption,count) => {
  if (caption ? !meta.content || !visible(meta.content) || exactText(meta.content) !== caption :
      meta.content && exactText(meta.content) !== '') return false;
  const pictures = findAll(row,'img[src^="https://pbs.twimg.com/media/"]').filter(meta.own);
  return pictures.length === count && !findAll(row,'video,audio').some(meta.own);
};
