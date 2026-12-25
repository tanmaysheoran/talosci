import { readFileSync, statSync, writeFileSync } from "node:fs";
import http from "node:http";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const site = path.join(root, "site");
const { chromium } = createRequire(path.join(root, "web/package.json"))("@playwright/test");
const named = new RegExp(process.argv[2] ?? ".");
const wanted = { test: (source) => /-(drawn|compare-\w+)-1200/.test(source) && named.test(source) };
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml" };

const server = http.createServer((request, response) => {
  try {
    let file = path.join(site, decodeURIComponent(new URL(request.url, "http://site").pathname));
    if (statSync(file).isDirectory()) file = path.join(file, "index.html");
    response.writeHead(200, { "content-type": types[path.extname(file)] ?? "application/octet-stream" });
    response.end(readFileSync(file));
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));

const browser = await chromium.launch({ args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader"] });
const context = await browser.newContext({ viewport: { width: 1300, height: 900 }, deviceScaleFactor: 2 });
await context.addInitScript(() => {
  const original = HTMLCanvasElement.prototype.getContext;
  HTMLCanvasElement.prototype.getContext = function getContext(type, options) {
    const relaxed = { ...options, failIfMajorPerformanceCaveat: false, preserveDrawingBuffer: true };
    return original.call(this, type, relaxed);
  };
});

const jobs = [];
const scout = await context.newPage();
await scout.goto(`http://127.0.0.1:${server.address().port}/`, { waitUntil: "domcontentloaded" });
for (const number of [0, 1]) {
  const shots = await scout.locator("[data-scene]").nth(number).locator("[data-image]").evaluateAll((all) => all.map((shot) => ({
    version: shot.dataset.image,
    near: shot.querySelector(".near").getAttribute("src"),
    past: shot.querySelector(".past").getAttribute("src"),
  })));
  shots.filter(({ near, past }) => wanted.test(near) || wanted.test(past)).forEach((shot) => jobs.push({ number, ...shot }));
}
await scout.close();

async function take({ number, version, near, past }) {
  const page = await context.newPage();
  await page.goto(`http://127.0.0.1:${server.address().port}/`, { waitUntil: "domcontentloaded" });
  const stage = page.locator("[data-scene]").nth(number);
  await stage.evaluate((element, chosen) => {
    Object.assign(element.style, { inset: "0 auto auto 0", width: "600px", height: "450px" });
    element.querySelectorAll("[data-image]").forEach((shot) => { shot.hidden = shot.dataset.image !== chosen; });
    element.closest("[data-viewer]").querySelector("[data-rotate]").click();
  }, version);
  await page.waitForFunction((index) =>
    document.querySelectorAll("[data-scene]")[index].classList.contains("is-live"), number, { timeout: 90000 });
  for (const [side, source] of [[100, near], [0, past]]) {
    if (!wanted.test(source)) continue;
    await stage.evaluate(async (element, value) => {
      const { seamOf } = await import("/scripts/seam.js");
      seamOf(element.closest("[data-viewer]")).jump(value);
    }, side);
    await page.waitForTimeout(1500);
    for (const width of [1200, 600]) {
      const data = await stage.locator("canvas").evaluate((view, across) => {
        const copy = Object.assign(document.createElement("canvas"), { width: across, height: across * 0.75 });
        const paint = copy.getContext("2d");
        paint.imageSmoothingQuality = "high";
        paint.drawImage(view, 0, 0, copy.width, copy.height);
        paint.globalCompositeOperation = "destination-in";
        for (const [x, y] of [[copy.width, 0], [0, copy.height]]) {
          const fade = paint.createLinearGradient(0, 0, x, y);
          [[0, 0], [0.04, 1], [0.96, 1], [1, 0]].forEach(([at, alpha]) => fade.addColorStop(at, `rgb(0 0 0 / ${alpha})`));
          paint.fillStyle = fade;
          paint.fillRect(0, 0, copy.width, copy.height);
        }
        return copy.toDataURL("image/webp", 0.86);
      }, width);
      writeFileSync(path.join(site, source.replace("1200", width)), Buffer.from(data.split(",")[1], "base64"));
    }
    console.log(source);
  }
  await page.close();
}

const workers = Array.from({ length: 3 }, async () => { while (jobs.length) await take(jobs.shift()); });
await Promise.all(workers);
await browser.close();
server.close();
