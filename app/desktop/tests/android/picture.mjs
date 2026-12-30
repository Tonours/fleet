import { crc32, deflateSync } from 'node:zlib';

function chunk(kind, body) {
  const bytes = Buffer.concat([Buffer.from(kind), body]);
  const ends = Buffer.alloc(8);
  ends.writeUInt32BE(body.length);
  ends.writeUInt32BE(crc32(bytes), 4);
  return Buffer.concat([ends.subarray(0, 4), bytes, ends.subarray(4)]);
}

/** A white PNG with these `dark` modules, rows of booleans, drawn `scale` wide around `at`. */
export function png(dark, [width, height], scale, at) {
  const [left, top] = [at[0] - (scale * dark[0].length) / 2, at[1] - (scale * dark.length) / 2];
  const lines = [];
  for (let y = 0; y < height; y += 1) {
    const row = dark[Math.floor((y - top) / scale)] ?? [];
    const line = Buffer.alloc(width + 1, 255);
    line[0] = 0;
    for (let x = 0; x < width; x += 1) if (row[Math.floor((x - left) / scale)]) line[x + 1] = 0;
    lines.push(line);
  }
  const head = Buffer.alloc(13);
  head.writeUInt32BE(width);
  head.writeUInt32BE(height, 4);
  head.set([8, 0, 0, 0, 0], 8);
  return Buffer.concat([
    Buffer.from('89504e470d0a1a0a', 'hex'),
    chunk('IHDR', head),
    chunk('IDAT', deflateSync(Buffer.concat(lines))),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}
