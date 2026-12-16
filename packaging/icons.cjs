// Regenerate the desktop icons from the SVG master. Only needed when the artwork changes.
// npm install --prefix packaging --no-save --package-lock=false @resvg/resvg-js@2.6.2
// node packaging/icons.cjs
const fs = require("node:fs");
const path = require("node:path");
const { Resvg } = require("@resvg/resvg-js");

const dir = path.join(__dirname, "../assets/app-icon");
const master = path.join(dir, "openarchistudio");
const svg = fs.readFileSync(master + ".svg", "utf8");
const png = (source, size) => new Resvg(source, { fitTo: { mode: "width", value: size } }).render().asPng();
for (const size of [16, 24, 32, 48, 64, 128, 256, 512]) {
    fs.writeFileSync(master + "-" + size + ".png", png(svg, size));
}

// Each ICO directory entry points to its own PNG. A zero width denotes 256 pixels.
const sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
const images = sizes.map(size => png(svg, size));
const directory = Buffer.alloc(6 + 16 * sizes.length);
directory.writeUInt16LE(1, 2);
directory.writeUInt16LE(sizes.length, 4);
let offset = directory.length;
images.forEach((image, i) => {
    const entry = 6 + i * 16;
    directory[entry] = directory[entry + 1] = sizes[i] % 256;
    directory.writeUInt16LE(1, entry + 4);
    directory.writeUInt16LE(32, entry + 6);
    directory.writeUInt32LE(image.length, entry + 8);
    directory.writeUInt32LE(offset, entry + 12);
    offset += image.length;
});
fs.writeFileSync(master + ".ico", Buffer.concat([directory, ...images]));

// Centre the 248-unit tile on the macOS grid (824 pixels of a 1024-pixel canvas).
const side = 248 * 1024 / 824;
const origin = (256 - side) / 2;
const mac = svg.replace('viewBox="0 0 256 256"', `viewBox="${origin} ${origin} ${side} ${side}"`);
function chunk(type, data) {
    const header = Buffer.alloc(8);
    header.write(type, "ascii");
    header.writeUInt32BE(8 + data.length, 4);
    return Buffer.concat([header, data]);
}
const macSizes = { icp4: 16, icp5: 32, icp6: 64, ic07: 128, ic08: 256, ic09: 512,
    ic11: 32, ic12: 64, ic13: 256, ic14: 512, ic10: 1024 };
const icons = Object.entries(macSizes).map(([type, size]) => chunk(type, png(mac, size)));
fs.writeFileSync(master + ".icns", chunk("icns", Buffer.concat(icons)));

const website = path.join(__dirname, "../website-main");
if (fs.existsSync(website)) {
    fs.copyFileSync(master + ".svg", path.join(website, "assets/logo.svg"));
    fs.copyFileSync(master + ".svg", path.join(website, "favicon.svg"));
    fs.copyFileSync(master + ".ico", path.join(website, "favicon.ico"));
    fs.copyFileSync(master + "-256.png", path.join(website, "apple-touch-icon.png"));
}
