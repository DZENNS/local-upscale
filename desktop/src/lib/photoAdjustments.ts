export const controls = [
  'exposure',
  'brightness',
  'shadows',
  'highlights',
  'contrast',
  'warmth',
  'saturation',
] as const;
export type Adjustments = Record<(typeof controls)[number], number>;
export const neutral: Adjustments = {
  exposure: 0,
  brightness: 0,
  shadows: 0,
  highlights: 0,
  contrast: 0,
  warmth: 0,
  saturation: 0,
};

export function adjustPixels(source: Uint8ClampedArray, output: Uint8ClampedArray, a: Adjustments) {
  // The host applies the same curve to the full-resolution image. Cache the
  // expensive linear-light conversion for the 256 possible preview values.
  const tone = new Float64Array(256);
  const temperature = new Float64Array(256);
  for (let i = 0; i < 256; i++) {
    const v = i / 255;
    const linear = v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
    const e = linear * 2 ** (a.exposure / 100);
    const t = Math.min(1, e <= 0.0031308 ? 12.92 * e : 1.055 * e ** (1 / 2.4) - 0.055);
    const weight = 4 * t * (1 - t);
    const light =
      t + (weight * (0.2 * a.brightness + 0.35 * (a.shadows * (1 - t) + a.highlights * t))) / 100;
    tone[i] = 255 * ((light - 0.5) * (1 + a.contrast / 100) + 0.5);
    temperature[i] = (255 * weight * 0.14 * a.warmth) / 100;
  }
  const saturation = 1 + a.saturation / 100;
  for (let i = 0; i < source.length; i += 4) {
    const r = tone[source[i]] + temperature[source[i]];
    const g = tone[source[i + 1]];
    const b = tone[source[i + 2]] - temperature[source[i + 2]];
    const luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    output[i] = luma + (r - luma) * saturation;
    output[i + 1] = luma + (g - luma) * saturation;
    output[i + 2] = luma + (b - luma) * saturation;
    output[i + 3] = source[i + 3];
  }
}

export function adjustPreview(image: HTMLImageElement, settings?: Adjustments) {
  const canvas = document.createElement('canvas');
  canvas.setAttribute('aria-hidden', 'true');
  canvas.style.position = 'absolute';
  let original: ImageData | undefined;
  let output: ImageData | undefined;
  let url = '';
  let frame = 0;
  function clear() {
    canvas.remove();
    image.style.visibility = '';
    original = output = undefined;
    url = '';
  }
  function draw() {
    if (!settings || !image.complete || !image.naturalWidth) return clear();
    const context = canvas.getContext('2d', { willReadFrequently: true });
    if (!context) return;
    if (url !== image.src || !original || !output) {
      // Colour correction is interactive and should not allocate tens of
      // megapixels of ImageData on a small unified-memory Mac. Only the preview
      // is downsampled; the Rust host always corrects the complete output.
      const scale = Math.min(1, 1600 / Math.max(image.naturalWidth, image.naturalHeight));
      canvas.width = Math.max(1, Math.round(image.naturalWidth * scale));
      canvas.height = Math.max(1, Math.round(image.naturalHeight * scale));
      context.drawImage(image, 0, 0, canvas.width, canvas.height);
      try {
        original = context.getImageData(0, 0, canvas.width, canvas.height);
      } catch {
        clear();
        return;
      }
      output = context.createImageData(canvas.width, canvas.height);
      url = image.src;
    }
    adjustPixels(original.data, output.data, settings);
    context.putImageData(output, 0, 0);
    syncGeometry();
    image.style.visibility = 'hidden';
    if (!canvas.isConnected) image.after(canvas);
  }
  function schedule() {
    cancelAnimationFrame(frame);
    frame = requestAnimationFrame(draw);
  }
  function syncGeometry() {
    canvas.className = image.className;
    canvas.style.cssText = image.style.cssText;
    canvas.style.visibility = 'visible';
    canvas.style.position = 'absolute';
    if (!image.classList.contains('region-image')) {
      canvas.style.inset = '0';
      canvas.style.width = '100%';
      canvas.style.height = '100%';
    }
  }
  const observer = new MutationObserver(syncGeometry);
  observer.observe(image, { attributes: true, attributeFilter: ['style'] });
  image.addEventListener('load', schedule);
  schedule();
  return {
    update(next?: Adjustments) {
      settings = next;
      schedule();
    },
    destroy() {
      cancelAnimationFrame(frame);
      observer.disconnect();
      image.removeEventListener('load', schedule);
      clear();
    },
  };
}
