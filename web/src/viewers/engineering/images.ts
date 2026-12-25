const PNG_SIGNATURE = [137, 80, 78, 71, 13, 10, 26, 10];
export const TEXTURE_PIXELS = 16_777_216;

function pngSize(data: DataView): [number, number] {
  let offset = 8;
  let chunks = 0;
  if (data.byteLength < 33 || !PNG_SIGNATURE.every((byte, index) => data.getUint8(index) === byte)
    || data.getUint32(8) !== 13 || data.getUint32(12) !== 0x49484452) throw new Error("Invalid embedded PNG.");
  while (offset + 12 <= data.byteLength && chunks++ < 16_384) {
    const length = data.getUint32(offset);
    const tag = data.getUint32(offset + 4);
    offset += length + 12;
    if (tag === 0x6163544c) throw new Error("Animated PNG textures are unsupported.");
    if (tag === 0x49454e44 && length === 0 && offset === data.byteLength) {
      return [data.getUint32(16), data.getUint32(20)];
    }
  }
  throw new Error("Invalid embedded PNG chunks.");
}

function jpegSize(data: DataView): [number, number] {
  if (data.byteLength < 4 || data.getUint16(0) !== 0xffd8) throw new Error("Invalid embedded JPEG.");
  let offset = 2;
  while (offset + 4 <= data.byteLength && data.getUint8(offset++) === 0xff) {
    while (offset < data.byteLength && data.getUint8(offset) === 0xff) offset++;
    if (offset + 2 >= data.byteLength) break;
    const marker = data.getUint8(offset++);
    const length = data.getUint16(offset);
    if (length < 2 || offset + length > data.byteLength || marker === 0xda || marker === 0xd9) break;
    if ([0xc0, 0xc1, 0xc2].includes(marker) && length >= 8) {
      return [data.getUint16(offset + 5), data.getUint16(offset + 3)];
    }
    offset += length;
  }
  throw new Error("Invalid or unsupported embedded JPEG frame.");
}

export function imagePixels(data: DataView, mime: unknown): number {
  if (mime !== "image/png" && mime !== "image/jpeg") throw new Error("Only embedded PNG and JPEG textures are supported.");
  const [width, height] = mime === "image/png" ? pngSize(data) : jpegSize(data);
  if (!width || !height || width > 4096 || height > 4096) throw new Error("The embedded image exceeds the dimension limit.");
  return width * height;
}

export function previewImageUrl(encoded: string): string {
  const decoded = atob(encoded);
  const bytes = Uint8Array.from(decoded, (character) => character.charCodeAt(0));
  imagePixels(new DataView(bytes.buffer), "image/png");
  return URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
}
