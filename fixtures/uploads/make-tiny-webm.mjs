// Writes fixtures/uploads/tiny.webm: a minimal EBML header with DocType "webm", then a Void element
// padding the file past 256 bytes (what the upload sniffer needs to call it WebM). It holds no
// audio; tests that need sound send a WAV fixture alongside (fixtures/speech). Run: node fixtures/uploads/make-tiny-webm.mjs
import { writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const header = [
  0x42, 0x86, 0x81, 0x01, // EBMLVersion 1
  0x42, 0xf7, 0x81, 0x01, // EBMLReadVersion 1
  0x42, 0xf2, 0x81, 0x04, // EBMLMaxIDLength 4
  0x42, 0xf3, 0x81, 0x08, // EBMLMaxSizeLength 8
  0x42, 0x82, 0x84, ...Buffer.from('webm'), // DocType "webm"
  0x42, 0x87, 0x81, 0x02, // DocTypeVersion 2
  0x42, 0x85, 0x81, 0x02, // DocTypeReadVersion 2
];
const ebml = [0x1a, 0x45, 0xdf, 0xa3, 0x80 | header.length, ...header];
// The Void element: ID 0xEC, a two-byte size, then zeros up to 300 bytes.
const pad = 300 - ebml.length - 3;
const out = Buffer.from([...ebml, 0xec, 0x40 | (pad >> 8), pad & 0xff, ...new Array(pad).fill(0)]);
writeFileSync(join(dirname(fileURLToPath(import.meta.url)), 'tiny.webm'), out);
