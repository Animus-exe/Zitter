const uploadPhotos = (key, review, media, picker, area, submit) => {
  try {
    if (media.payload?.length !== media.count) return 'mismatch';
    const transfer = new DataTransfer();
    const expected = [];
    for (const [index, encoded] of media.payload.entries()) {
      const binary = atob(encoded);
      const bytes = new Uint8Array(binary.length);
      for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i);
      transfer.items.add(new File([bytes], 'photo-' + (index + 1) + '.jpg',
        {type:'image/jpeg', lastModified:0}));
      // A detached reference image is used only to compare the pixels of
      // local blob previews. No URLs, filenames or paths are requested.
      const image = new Image();
      image.src = 'data:image/jpeg;base64,' + encoded;
      expected.push(image);
    }
    if (transfer.files.length !== media.count) return 'mismatch';
    picker.files = transfer.files;
    const files = Array.from(picker.files);
    if (files.length !== media.count || files.some((file,i) =>
        file.name !== 'photo-' + (i+1) + '.jpg' || file.type !== 'image/jpeg' ||
        file.size !== transfer.files[i].size)) return 'mismatch';
    review.nodes.add(submit);
    review.nodes.add(picker);
    review.media = {
      binding:media.binding, path:location.pathname, scope:new WeakRef(area),
      expected, files:files.map(file => new WeakRef(file)), ready:null
    };
    globalThis[key] = review;
    // One explicit preparation supplies the complete selection at once.
    picker.dispatchEvent(new Event('change', {bubbles:true}));
    return 'uploading';
  } catch {
    return 'mismatch';
  }
};
