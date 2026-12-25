import { readFileSync, statSync, writeFileSync } from "node:fs";
import http from "node:http";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../..");
const site = path.join(root, "site");
const { chromium } = createRequire(path.join(root, "web/package.json"))("@playwright/test");
const wanted = new RegExp(process.argv[2] ?? ".");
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

for (const number of [0, 1, 2, 3]) {
  const page = await context.newPage();
  await page.goto(`http://127.0.0.1:${server.address().port}/`, { waitUntil: "domcontentloaded" });
  const stage = page.locator("[data-scene]").nth(number);
  const images = await stage.locator("img[data-image]").evaluateAll((all) =>
    all.map((image) => [image.dataset.image, image.getAttribute("src")]));
  const chosen = images.filter(([, source]) => wanted.test(source));
  if (chosen.length) {
    await stage.evaluate((element) => Object.assign(element.style, { width: "600px", height: "450px" }));
    await stage.locator("[data-rotate]:not([hidden])").evaluate((button) => button.click());
  }
  for (const [version, source] of chosen) {
    await stage.locator(`xpath=ancestor::article//button[@data-show="${version}"]`).evaluate((button) => button.click());
    await page.waitForFunction((index) =>
      document.querySelectorAll("[data-scene]")[index].classList.contains("is-live"), number, { timeout: 60000 });
    await page.waitForTimeout(2500);
    for (const width of [1200, 600]) {
      const data = await stage.locator("canvas").evaluate((view, across) => {
        const copy = Object.assign(document.createElement("canvas"), { width: across, height: across * 0.75 });
        const paint = copy.getContext("2d");
        paint.imageSmoothingQuality = "high";
        paint.drawImage(view, 0, 0, copy.width, copy.height);
        return copy.toDataURL("image/webp", 0.86);
      }, width);
      writeFileSync(path.join(site, source.replace("1200", width)), Buffer.from(data.split(",")[1], "base64"));
    }
    console.log(source);
  }
  await page.close();
}
await browser.close();
server.close();
