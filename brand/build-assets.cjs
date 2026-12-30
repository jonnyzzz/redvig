const { readFile, writeFile } = require('node:fs/promises');
const { join } = require('node:path');
const sharp = require('sharp');

const assets = join(__dirname, 'assets');
const paper = '#FBF8F3';
const ink = '#221F1C';
const muted = '#62574F';
const line = '#DBD2C7';
const signal = '#E34A3C';
const soft = '#F1E9DF';

function svg(width, height, title, contents) {
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}" role="img">
  <title>${title}</title>
${contents}
</svg>
`;
}

async function writeSvg(name, source) {
  await writeFile(join(assets, name), source);
}

function raster(source, width, height) {
  return sharp(Buffer.from(source)).resize(width, height).png().toBuffer();
}

async function writePng(name, source, width, height) {
  await writeFile(join(assets, name), await raster(source, width, height));
}

async function writeFavicon(mark) {
  const sizes = [16, 32, 48];
  const pngs = await Promise.all(sizes.map(size => raster(mark, size, size)));
  const header = Buffer.alloc(6 + sizes.length * 16);
  header.writeUInt16LE(1, 2);
  header.writeUInt16LE(sizes.length, 4);
  let offset = header.length;
  for (const [index, size] of sizes.entries()) {
    const entry = 6 + index * 16;
    header[entry] = size;
    header[entry + 1] = size;
    header.writeUInt16LE(1, entry + 4);
    header.writeUInt16LE(32, entry + 6);
    header.writeUInt32LE(pngs[index].length, entry + 8);
    header.writeUInt32LE(offset, entry + 12);
    offset += pngs[index].length;
  }
  await writeFile(join(assets, 'favicon.ico'), Buffer.concat([header, ...pngs]));
}

async function buildAssets() {
  const markSource = await readFile(join(__dirname, 'logos', '01-aperture.svg'), 'utf8');
  const wordSource = await readFile(join(__dirname, 'logos', 'wordmark.svg'), 'utf8');
  // The approved mark and outlined wordmark are the masters for every export.
  const markPath = markSource.match(/<path\b[^>]*\bd="([^"]+)"/)[1];
  const wordPaths = wordSource.match(/^    <path .+$/gm).join('\n');
  const markShape = color => `  <path fill="${color}" d="${markPath}"/>`;
  const wordShape = (color, transform) => `  <g fill="${color}" transform="${transform}">
${wordPaths}
  </g>`;
  const lockupShape = (markColor, wordColor) => `${markShape(markColor)}
${wordShape(wordColor, 'translate(70 1)')}`;

  for (const [name, markColor, wordColor] of [
    ['logo-light.svg', signal, ink],
    ['logo-dark.svg', signal, paper],
    ['logo-ink.svg', ink, ink],
    ['logo-white.svg', '#FFFFFF', '#FFFFFF'],
  ]) {
    const logo = svg(261, 64, 'redvig', lockupShape(markColor, wordColor));
    await writeSvg(name, logo);
    if (name === 'logo-light.svg' || name === 'logo-dark.svg') {
      await writePng(name.replace('.svg', '.png'), logo, 783, 192);
    }
  }

  const mark = svg(64, 64, 'redvig Aperture', markShape(signal));
  const appIcon = svg(512, 512, 'redvig app icon', `  <rect width="512" height="512" fill="${paper}"/>
  <g transform="translate(64 64) scale(6)">
${markShape(signal)}
  </g>`);
  await Promise.all([
    writeSvg('mark.svg', mark),
    writeSvg('mark-ink.svg', svg(64, 64, 'redvig Aperture', markShape(ink))),
    writeSvg('mark-white.svg', svg(64, 64, 'redvig Aperture', markShape('#FFFFFF'))),
    writeSvg('app-icon.svg', appIcon),
    writePng('mark-512.png', mark, 512, 512),
    writeFavicon(mark),
    writePng('favicon-32.png', mark, 32, 32),
    writePng('apple-touch-icon.png', appIcon, 180, 180),
    writePng('avatar-512.png', appIcon, 512, 512),
  ]);

  // The share card shows one measurement. Its numbers come from the data of the website.
  const data = await readFile(join(__dirname, '..', 'website', 'data', 'speed.toml'), 'utf8');
  const [, count, ripgrep, redvig] = data.match(/repository = "intellij-community"\nfiles = (\d+)\n(?:grep_ms = \d+\n)?rg_ms = (\d+)\nredvig_ms = (\d+)/);
  const [, version] = data.match(/^version = "(.+)"/m);
  const [, names] = data.match(/^names_large = (\d+)/m);
  const files = Number(count).toLocaleString('en-US');
  const times = Math.round(ripgrep / redvig);
  const bar = 720;
  const font = 'font-family="Inter Tight, system-ui, -apple-system, Helvetica, Arial, sans-serif"';
  // A link preview is often small: first what redvig is, then the one measurement.
  const card = svg(1200, 630, `redvig — faster coding agents in large repositories; ${times}× faster search than ripgrep in intellij-community`, `  <rect width="1200" height="630" fill="${paper}"/>
  <g transform="translate(56 42) scale(.9)">
${lockupShape(signal, ink)}
  </g>
  <g fill="${ink}" ${font} font-weight="700">
    <text x="1139" y="80" text-anchor="end" font-size="32">redvig.dev</text>
    <text x="57" y="208" font-size="92" letter-spacing="-3.4">Faster coding agents</text>
    <text x="57" y="304" font-size="92" letter-spacing="-3.4">in large repositories.</text>
    <text x="61" y="366" font-size="33" font-weight="500" fill="${muted}">Code search for AI agents: text, declarations, and uses.</text>
    <text x="1144" y="500" text-anchor="end" font-size="118" letter-spacing="-5" fill="${signal}">${times}×</text>
    <text x="1139" y="546" text-anchor="end" font-size="30">faster search</text>
  </g>
  <g ${font} font-size="30" font-weight="700" fill="${ink}">
    <text x="61" y="440" fill="${muted}">ripgrep</text>
    <text x="${61 + bar}" y="440" text-anchor="end" fill="${muted}">${Number(ripgrep).toLocaleString('en-US')} ms</text>
    <rect x="61" y="452" width="${bar}" height="26" rx="5" fill="${line}"/>
    <text x="61" y="522">redvig</text>
    <text x="${61 + bar}" y="522" text-anchor="end">${redvig} ms</text>
    <rect x="61" y="534" width="${(bar * redvig / ripgrep).toFixed(1)}" height="26" rx="3" fill="${signal}"/>
  </g>
  <g fill="${muted}" ${font} font-size="21">
    <text x="61" y="598">Finding a name in the ${files} files of intellij-community. Index built, ${names} names, redvig ${version}, on a Mac.</text>
  </g>`);
  await Promise.all([
    writeSvg('social-card.svg', card),
    writePng('social-card.png', card, 1200, 630),
    writePng('../../website/static/assets/preview.png', card, 1200, 630),
  ]);
}

buildAssets().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
