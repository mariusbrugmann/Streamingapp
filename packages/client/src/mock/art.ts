/**
 * Pictures for invented titles, drawn here so that they need no network and belong to nobody.
 * Each is drawn on 900 by 600. A poster shows the 400 in the middle, a wide picture all of it.
 */
type Draw = () => string;

const grad = (id: string, stops: string[]) =>
  `<linearGradient id="${id}" x2="0" y2="1">` + stops.map((colour, n) =>
    `<stop offset="${n / (stops.length - 1)}" stop-color="${colour}"/>`).join("") +
  "</linearGradient>";
const sky = (...stops: string[]) =>
  `<defs>${grad("s", stops)}</defs><path fill="url(#s)" d="M0 0h900v600H0z"/>`;
const glow = (x: number, y: number, r: number, colour: string, strength = 0.8) => {
  const id = `g${x}-${y}-${r}`;
  return `<radialGradient id="${id}"><stop stop-color="${colour}" stop-opacity="${strength}"/>` +
    `<stop offset="1" stop-color="${colour}" stop-opacity="0"/></radialGradient>` +
    `<circle cx="${x}" cy="${y}" r="${r}" fill="url(#${id})"/>`;
};
const disc = (x: number, y: number, r: number, fill: string) =>
  `<circle cx="${x}" cy="${y}" r="${r}" fill="${fill}"/>`;
const box = (x: number, y: number, w: number, h: number, fill: string, round = 0) =>
  `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${round}" fill="${fill}"/>`;
const shape = (fill: string, d: string) => `<path fill="${fill}" d="${d}"/>`;
const line = (stroke: string, width: number, d: string) =>
  `<path fill="none" stroke="${stroke}" stroke-width="${width}" stroke-linecap="round" d="${d}"/>`;
/** The same thing many times, each a little different but the same on every run. */
const many = (count: number, draw: (n: number, a: number, b: number) => string) =>
  Array.from({ length: count }, (_, n) =>
    draw(n, (n * 0.6180339) % 1, (n * 0.7548777 + 0.31) % 1)).join("");
const stars = (count: number, colour = "#fff") =>
  many(count, (n, a, b) => disc(Math.round(a * 900), Math.round(b * 330), n % 5 ? 1.3 : 2.4, colour));
const pine = (x: number, y: number, h: number, fill: string) =>
  shape(fill, `M${x} ${y - h}L${x + h * 0.24} ${y}H${x - h * 0.24}z`);
const lantern = (x: number, y: number, s: number) =>
  glow(x, y, Math.round(74 * s), "#ffb45e", 0.55) +
  `<g transform="translate(${x} ${y}) scale(${s})">` +
  `<path fill="#ff9d3f" d="M-19-24h38l5 40q-24 11-48 0z"/>` +
  `<path fill="#ffe0a3" d="M-10-20h20l3 34q-13 6-26 0z"/></g>`;

const SCENES: Record<string, Draw> = {
  "The Quiet Harbour": () => sky("#f7b27a", "#ef7d63", "#7c3f63") + glow(450, 300, 260, "#ffe3b0") +
    disc(450, 300, 62, "#fff1cf") + shape("#5c3159", "M0 330q160-70 300-20t260-10 340 20v80H0z") +
    box(0, 372, 900, 228, "#3a2349") +
    many(16, (n, a) => box(Math.round(450 - 90 + a * 90 - n * 2), 384 + n * 13, 90 + n * 5, 3, "#f3a27a", 1)) +
    shape("#1d1230", "M340 452h210l-34 40H372zM442 300v146h-88zM452 330v116h64z") + box(444, 290, 5, 164, "#1d1230"),
  "Paper Lanterns": () => sky("#0d1b3e", "#28346b", "#6a4a7c") + stars(60, "#c9d2ff") +
    shape("#141c40", "M0 420l130-90 120 70 170-130 150 120 140-80 190 110v180H0z") +
    box(0, 480, 900, 120, "#0b1230") + lantern(450, 210, 2.1) + lantern(352, 340, 1.25) +
    lantern(566, 352, 1.05) + lantern(300, 150, 0.7) + lantern(598, 130, 0.75) + lantern(160, 260, 1.2) +
    lantern(748, 240, 1.4) + lantern(90, 120, 0.6) + lantern(830, 110, 0.6) + glow(450, 540, 210, "#ffb45e", 0.35),
  "Nine Winters": () => sky("#dcecf5", "#a9cbe0", "#7fa8c9") + disc(560, 130, 44, "#fff") +
    shape("#8fb4d0", "M0 360l170-150 110 90 190-210 170 190 110-80 150 130v270H0z") +
    shape("#fff", "M470 90l74 82-40-8-30 24-28-26-36 10z") + shape("#eef6fb", "M0 430q220-60 450-10t450-10v190H0z") +
    many(9, (n) => pine(285 + n * 42, 470 + (n % 3) * 22, 86 + (n % 4) * 18, "#23465f")) +
    many(70, (_n, a, b) => disc(Math.round(a * 900), Math.round(b * 600), 2.6, "#fff")),
  "Glass Orchard": () => sky("#0f4a45", "#1d7a68", "#b8d98a") + glow(450, 420, 330, "#f2f2a8", 0.6) +
    many(5, (n) => { const x = 90 + n * 180; return line("#0b2f2d", 14, `M${x} 600V400`) +
      `<circle cx="${x}" cy="330" r="112" fill="#a5efd8" fill-opacity=".3" stroke="#d9fff2" stroke-width="3"/>` +
      many(7, (m, a, b) => disc(Math.round(x - 70 + a * 140), Math.round(270 + b * 130), 13, m % 2 ? "#ff7a5c" : "#ffd166")); }) +
    box(0, 560, 900, 40, "#0b2f2d"),
  "The Cartographer": () => box(0, 0, 900, 600, "#e8d3a4") +
    many(9, (n) => line("#c29a5b", 3, `M${-40 + n * 6} ${70 + n * 62}q230-${90 - n * 8} 470 0t520-${20 + n * 6}`)) +
    shape("#6f9f94", "M560 0q-60 150 20 260t-60 340h380V0z") + line("#b5432e", 7, "M300 520q40-120 120-130t90-150 90-90") +
    many(5, (n) => disc([300, 372, 452, 520, 598][n]!, [520, 414, 372, 226, 152][n]!, 10, "#b5432e")) +
    `<g transform="translate(450 300)">` + `<circle r="84" fill="#f6e7c5" stroke="#4a3320" stroke-width="7"/>` +
    shape("#b5432e", "M0-70l16 70h-32z") + shape("#4a3320", "M0 70l16-70h-32z") + "</g>",
  "Salt and Signal": () => sky("#1a2747", "#31517a", "#e79a6b") + stars(30) +
    shape("#ffe9b0", "M450 196L0 60v110zM450 196L900 90v130z") .replace('fill="#ffe9b0"', 'fill="#ffe9b0" fill-opacity=".38"') +
    glow(450, 196, 130, "#ffe9b0") + shape("#f4efe6", "M424 226h52l18 250h-88z") +
    shape("#c8452f", "M420 290h60l5 56h-70zM411 400h78l5 56h-88z") + box(420, 172, 60, 50, "#fff3c4", 4) +
    shape("#1c2338", "M410 172l40-34 40 34z") + shape("#101a33", "M250 600q80-140 200-130t210 130z") +
    many(12, (_n, a, b) => line("#7fa3c0", 3, `M${Math.round(a * 860)} ${Math.round(500 + b * 90)}q16-9 32 0`)),
  "Low Tide Radio": () => sky("#f6d9c9", "#e9a6a0", "#86618d") + disc(600, 170, 54, "#fff4e2") +
    box(0, 400, 900, 200, "#c98f84") + many(9, (n) => box(60 + n * 97, 440 + (n % 4) * 32, 120, 7, "#e9bfb0", 3)) +
    line("#3c2748", 7, "M522 262l64-150") + box(330, 256, 240, 156, "#3c2748", 22) + disc(402, 334, 50, "#e8b26f") +
    disc(402, 334, 30, "#3c2748") + box(474, 290, 74, 32, "#ffe9bd", 6) + disc(492, 366, 13, "#e8b26f") +
    disc(532, 366, 13, "#e8b26f") + many(4, (n) => line("#fff4e2", 5, `M${606 + n * 26} ${70 - n * 12}q${30 + n * 8} 44 0 ${88 + n * 22}`)),
  "A Field of Clocks": () => sky("#ffd36e", "#f7a44c", "#d96b3a") + shape("#7d3b2c", "M0 420q240-70 460-20t440-20v220H0z") +
    many(9, (n, a) => { const x = 50 + n * 100, y = 270 + Math.round(a * 90), r = n % 2 ? 40 : 58, w = 6.28 * a;
      return line("#4a2320", 7, `M${x} ${y}V600`) + disc(x, y, r, "#fff3d6") +
        `<circle cx="${x}" cy="${y}" r="${r}" fill="none" stroke="#4a2320" stroke-width="6"/>` +
        line("#4a2320", 5, `M${x} ${y}l${Math.round(Math.cos(w) * r * 0.6)} ${Math.round(Math.sin(w) * r * 0.6)}M${x} ${y}v-${Math.round(r * 0.7)}`); }),
  "Northbound": () => sky("#071a2b", "#0c3b4d", "#125e60") + stars(50) +
    many(6, (n) => `<path fill="none" stroke="${n % 2 ? "#5df0b0" : "#7ad7f0"}" stroke-opacity=".3" stroke-width="${46 - n * 5}" d="M-20 ${210 - n * 24}q240-${130 - n * 12} 470-20t470-60"/>`) +
    shape("#061420", "M0 440l150-80 160 60 200-110 180 100 210-70v260H0z") + shape("#0a2233", "M450 400L250 600h400z") +
    line("#d7e6ea", 5, "M450 410L342 600M450 410l108 190") + many(7, (n) => box(450 - 10 - n * 13, 430 + n * 24, 20 + n * 26, 4, "#8aa7ad")) +
    disc(450, 398, 9, "#ffd98a") + glow(450, 398, 80, "#ffd98a"),
  "The Last Greenhouse": () => sky("#3a3f63", "#8b6b86", "#e5a184") + box(0, 470, 900, 130, "#2a2740") +
    glow(450, 370, 280, "#c7f58c", 0.55) + shape("#eaffc8", "M280 490V300q170-150 340 0v190z").replace('fill="', 'fill-opacity=".34" fill="') +
    many(6, (n) => line("#f1ffd9", 4, `M${280 + n * 68} 490V${[300, 254, 229, 229, 254, 300][n]}`)) +
    line("#f1ffd9", 5, "M280 490V300q170-150 340 0v190zM280 372h340") +
    many(7, (n) => shape(n % 2 ? "#2f7d4f" : "#1f5a41", `M${312 + n * 46} 490q-40-60 0-${100 + (n % 3) * 34}q40 60 0 ${100 + (n % 3) * 34}z`)),
  "Copper Rain": () => sky("#40211f", "#8a4327", "#e08a45") + many(9, (n, a) => box(n * 104 - 10, 300 - Math.round(a * 130), 92, 400, n % 2 ? "#2c1518" : "#3a1c1c")) +
    many(40, (_n, a, b) => box(Math.round(a * 880), Math.round(280 + b * 260), 10, 14, "#ffc36b")) +
    many(80, (_n, a, b) => line("#ffb27a", 2, `M${Math.round(a * 940)} ${Math.round(b * 560)}l-12 40`)) +
    shape("#120a0f", "M372 440q78-96 156 0q-20-14-39 0-20-14-39 0-19-14-39 0-20-14-39 0z") + line("#120a0f", 6, "M450 384v170") +
    shape("#120a0f", "M424 600l8-110q18-22 36 0l8 110z"),
  "Small Hours": () => box(0, 0, 900, 600, "#16203d") + many(5, (n) => many(4, (m) => box(40 + n * 172, 40 + m * 142, 132, 104, (n * 3 + m) % 7 === 4 ? "#ffcf7d" : "#22305a", 4))) +
    glow(450, 234, 220, "#ffcf7d", 0.4) + box(384, 182, 132, 104, "#ffcf7d", 4) + shape("#16203d", "M428 286v-34q22-34 44 0v34z") +
    disc(450, 226, 15, "#16203d") + many(5, (n) => box(26, 150 + n * 142, 850, 8, "#0f1730")),
  "Tin Horizon": () => sky("#a9d6d5", "#f3e3b3", "#e7a15b") + disc(450, 330, 90, "#fff3cf") + shape("#8c4b36", "M0 400h900v200H0z") +
    shape("#6d3529", "M60 400l40-120h150l30 120zM640 400l24-160h120l40 160z") + line("#3d1f1e", 8, "M450 400V210M450 210l-64-30M450 210l64-30M450 210v72") +
    shape("#5a2a24", "M430 400L300 600h300L470 400z") + many(5, (n) => box(446 - n, 420 + n * 36, 8 + n * 3, 20, "#f3e3b3")),
  "The Understudy": () => box(0, 0, 900, 600, "#4d0f1f") + many(15, (n) => box(n * 62, 0, 30, 600, "#7a1a2e")) +
    shape("#ffe7b8", "M450-60L290 520h320z").replace('fill="', 'fill-opacity=".75" fill="') + `<ellipse cx="450" cy="522" rx="170" ry="34" fill="#ffe7b8"/>` +
    box(0, 540, 900, 60, "#260711") + disc(450, 342, 27, "#260711") + shape("#260711", "M414 520l8-120q28-34 56 0l8 120z"),
  "Moth Season": () => sky("#1d2a2b", "#36514a", "#8a9a5b") + glow(450, 250, 250, "#ffe9a8") + disc(450, 250, 48, "#fff6d8") +
    many(8, (n, a, b) => `<g transform="translate(${Math.round(290 + a * 320)} ${Math.round(120 + b * 320)}) rotate(${n * 47}) scale(${0.8 + b})">` +
      shape("#e9d9b6", "M0 0q-34-34-40 2t40 12q34 24 40-12T0 0z") + box(-3, -8, 6, 24, "#5b4634", 3) + "</g>") + line("#1a2020", 8, "M450-10v208"),
  "Far Ferry": () => sky("#c8dbe8", "#8fb0c8", "#4d728f") + box(0, 350, 900, 250, "#2f536f") + shape("#fff", "M322 352h256l-28 58H356z") +
    box(372, 304, 150, 48, "#fff", 4) + box(404, 270, 34, 34, "#d8503a") + many(5, (n) => box(384 + n * 27, 318, 14, 14, "#2f536f")) +
    line("#e9f2f8", 26, "M424 252q40-40 90-30t120-46").replace("<path", '<path stroke-opacity=".6"') + many(14, (_n, a, b) => line("#7fa3bd", 4, `M${Math.round(a * 860)} ${Math.round(430 + b * 150)}h46`)),
  "Every Other Tuesday": () => box(0, 0, 900, 600, "#f0c84b") + many(28, (n) => box(114 + (n % 7) * 98, 70 + Math.floor(n / 7) * 122, 82, 104, n % 14 === 3 ? "#d9402b" : "#fff6da", 10)) +
    disc(449, 122, 24, "#f0c84b") + disc(449, 366, 24, "#f0c84b"),
  "Hollow Pines": () => sky("#dfe6cf", "#9db79a", "#486a5c") + many(12, (n) => pine(n * 82, 480, 260 + (n % 3) * 50, "#7d9d88")) + many(9, (n) => pine(30 + n * 106, 600, 330 + (n % 4) * 50, "#2b4a42")) +
    shape("#122722", "M360 600V320q90-150 180 0v280z") + disc(430, 420, 7, "#ffd76a") + disc(468, 420, 7, "#ffd76a"),
  "The Lighthouse Exam": () => box(0, 0, 900, 600, "#2b6f8a") + box(316, 90, 268, 400, "#fdf6e3", 6) + many(7, (n) => box(352, 330 + n * 20, n % 3 === 2 ? 120 : 196, 6, "#a9bcc2", 3)) +
    shape("#d8503a", "M432 160h36l14 130h-64z") + box(434, 134, 32, 24, "#ffcf5c") + line("#ffcf5c", 9, "M420 146l-60-20M480 146l60-20") + shape("#f3a53c", "M590 420l70-190 26 10-70 190-28 22z"),
  "Second Snow": () => sky("#f3c9d6", "#c9c1e6", "#9db6e3") + shape("#fff", "M0 430q250-90 500-20t400-20v210H0z") + shape("#4b3a5e", "M400 420v-90l60-50 60 50v90z") + shape("#fff", "M384 338l76-66 76 66-12 8-64-54-64 54z") +
    box(444, 360, 32, 36, "#ffd98a") + many(80, (n, a, b) => disc(Math.round(a * 900), Math.round(b * 600), n % 4 ? 3 : 6, "#fff")),
  "Marble Street": () => sky("#f5efe6", "#e2cfc0") + many(5, (n) => { const x = 60 + n * 176; return box(x, 150, 84, 350, n % 2 ? "#cdb5a6" : "#fffaf2") + box(x - 14, 124, 112, 28, "#b0917f") + box(x - 14, 498, 112, 26, "#b0917f") + many(3, (m) => box(x + 16 + m * 22, 160, 6, 330, "#dcc8ba")); }) +
    box(0, 524, 900, 76, "#8d6e63") + shape("#d8503a", "M420 524q30-90 60 0z") + disc(450, 460, 13, "#3b2723"),
  "Slow Comet": () => sky("#0b0f2a", "#1f2358", "#59408a") + stars(90) + shape("#8fd8ff", "M560 170L120 470l400-262z").replace('fill="', 'fill-opacity=".5" fill="') + glow(560, 180, 110, "#c9f0ff") + disc(560, 180, 25, "#fff") +
    shape("#080a1c", "M0 520q220-60 450-20t450-10v110H0z") + shape("#080a1c", "M376 510l24-60 14 6-22 60zM366 440l90-40 10 24-90 38z"),
  "The Borrowed House": () => sky("#f9d58b", "#f0a065") + shape("#577a4a", "M0 460q240-60 450-20t450-10v170H0z") + box(346, 270, 208, 190, "#fdf3e1") + shape("#a63d2f", "M316 276l134-112 134 112z") + box(424, 366, 52, 94, "#3f6b76") +
    box(370, 304, 42, 42, "#3f6b76") + box(488, 304, 42, 42, "#ffd76a") + line("#7a4b2a", 6, "M346 466h208") + many(4, (n) => disc(366 + n * 56, 474, 15, "#3a2a22")),
  "Kite Weather": () => sky("#3fa3d9", "#9ad7ee", "#e9f6e4") + many(4, (n, a) => `<ellipse cx="${n * 260 + 60}" cy="${90 + Math.round(a * 180)}" rx="100" ry="26" fill="#fff" fill-opacity=".8"/>`) +
    shape("#6fae58", "M0 500q240-80 480-20t420-20v140H0z") + shape("#e8442e", "M470 90l66 90-66 110-66-110z") + shape("#ffd23f", "M470 90v200l66-110z") + line("#2d4a5a", 3, "M470 290q-60 80-20 130t-70 90") + many(3, (n) => shape("#ffd23f", `M${440 - n * 4} ${336 + n * 40}l-18-10v20zM${440 - n * 4} ${336 + n * 40}l18-10v20z`)),
};

/** Invented titles only. */
export const NAMES = Object.keys(SCENES);

/** A picture of this name. A name with a number has the picture of the one without. */
export function art(name: string, number: number, [width, height]: [number, number]): string {
  const base = name.replace(/ \d+$/, "");
  const scene = SCENES[base] ?? SCENES[NAMES[number % NAMES.length]!]!;
  const across = Math.min(900, 600 * (width / height));
  const down = across * (height / width);
  const view = [(900 - across) / 2, (600 - down) / 2, across, down].map(Math.round).join(" ");
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="${view}" width="${width}" height="${height}">` +
    `<title>${name}</title>${scene()}</svg>`;
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}

/** A scene of Paper Lanterns, as if it played: they rise over the water for ever. */
export function film(moving: boolean): string {
  const rising = many(26, (n) => {
    const x = Math.round(30 + ((n * 0.618) % 1) * 840);
    const b = (n * 0.4142 + 0.2) % 1;
    const size = 0.45 + ((n * 0.7321) % 1) * 0.9;
    const seconds = Math.round(46 / size);
    const move = moving
      ? `<animateTransform attributeName="transform" type="translate" from="0 700" to="26 -160" ` +
        `dur="${seconds}s" begin="-${Math.round(b * seconds)}s" repeatCount="indefinite"/>`
      : "";
    return `<g transform="translate(0 ${Math.round(b * 560)})">${move}${lantern(x, 0, size)}</g>`;
  });
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 47 900 506" preserveAspectRatio="xMidYMid slice">` +
    sky("#0a1534", "#233063", "#6a4a7c") + stars(70, "#c9d2ff") +
    shape("#141c40", "M0 420l130-90 120 70 170-130 150 120 140-80 190 110v180H0z") +
    box(0, 480, 900, 120, "#0b1230") + glow(450, 545, 330, "#ffb45e", 0.35) + rising +
    shape("#060a1c", "M0 600v-46q120-26 230 6l40 40zM560 600q8-26 34-30l116-6q40 4 60 36z") + "</svg>";
  return `data:image/svg+xml,${encodeURIComponent(svg)}`;
}
