"use strict";

const assert = require("node:assert/strict");
const { execFileSync, spawn } = require("node:child_process");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { createInterface } = require("node:readline");
const { pathToFileURL } = require("node:url");
const { chromium } = require("playwright");

const root = path.resolve(__dirname, "../..");
const core = fs.realpathSync(process.env.MARQDO_BIN);
const view = process.env.VIEW_BIN || path.join(root, "target/debug/marqdo-view");
const artifactDir = process.env.MQ_SCREENSHOT_DIR;
const temp = fs.mkdtempSync(path.join(os.tmpdir(), "mq-complete-browser-"));
const project = path.join(temp, "project");
const runCount = path.join(temp, "calls");
const wrapper = path.join(temp, "counted-core");

fs.cpSync(path.join(root, "examples/complete-reader"), project, { recursive: true });
fs.appendFileSync(path.join(project, "index.mq.md"), `
# @exec 示例甲

## @exec collect

\`params(enabled: Bool = true)\`

\`return {"enabled": enabled, "samples": [9007199254740993, "<img src='https://example.invalid/img.png'>"]}\`

## @exec collect_ref

\`return ref("#collect")\`

# @exec 示例乙

## @exec collect

\`return 2\`
`);
fs.writeFileSync(wrapper, `#!/usr/bin/env python3
import json, os, subprocess, sys, time
core, calls = ${JSON.stringify(core)}, ${JSON.stringify(runCount)}
args = sys.argv[1:]
if args[0] not in ('run','call'):
    os.execv(core, [core, *args])
assert args[args.index('--output') + 1] == 'jsonl' and '--observation-file' in args and '--json' not in args
with open(calls, 'a') as f: f.write(args[0]+'\\n')
if 'write_output' not in args:
    os.execv(core, [core, *args])
with subprocess.Popen([core, *args], stdout=subprocess.PIPE) as child:
    for line in child.stdout:
        sys.stdout.buffer.write(line)
        sys.stdout.buffer.flush()
        if json.loads(line)['kind'] == 'stdout.chunk': time.sleep(1.2)
    sys.exit(child.wait())
`, { mode: 0o700 });

async function awaitUrl(server) {
  const logger = createInterface({ input: server.stderr });
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("View startup timeout")), 8000);
    logger.on("line", line => {
      const url = line.match(/http:\/\/127\.0\.0\.1:\d+\//);
      if (url) {
        clearTimeout(timer);
        resolve(url[0]);
      }
    });
    server.once("exit", (code) => {
      clearTimeout(timer);
      reject(new Error("View exited " + code));
    });
    server.once("error", reject);
  });
}

async function screenshot(page, file) {
  if (!artifactDir) return;
  fs.mkdirSync(artifactDir, { recursive: true });
  await page.screenshot({ path: path.join(artifactDir, file), animations: "disabled" });
}

async function imagesLoaded(page, count) {
  const media = page.locator("img.mq-document-image");
  await media.nth(count - 1).waitFor({ state: "attached" });
  const loaded = await page.evaluate(async () => {
    const images = Array.from(document.querySelectorAll("img.mq-document-image"));
    await Promise.all(images.map(image => image.decode()));
    return images.filter(image => image.complete && image.naturalWidth > 0).length;
  });
  assert.equal(loaded, count);
}

async function verifyOffline(browser, url) {
  const offline = await browser.newContext({ javaScriptEnabled: false, offline: true });
  const page = await offline.newPage();
  const requests = [];
  page.on("request", request => requests.push(request.url()));
  await page.goto(url);
  await imagesLoaded(page, 1);
  assert.equal(await page.locator("math mfrac").count(), 1);
  assert.equal(await page.locator("script, [data-action=run], [data-action=call-function]").count(), 0);
  assert.equal(await page.locator(".mq-snapshot .mq-result-value code").innerText(), "4.0");
  assert.equal(await page.locator(".mq-snapshot [aria-label=stdout]").count(), 0);
  await screenshot(page, "offline-snapshot.png");
  await page.locator(".mq-snapshot").scrollIntoViewIfNeeded();
  await screenshot(page, "offline-result.png");
  await page.emulateMedia({ media: "print" });
  assert.equal(await page.locator(".mq-snapshot").isVisible(), true);
  await page.emulateMedia({ media: "screen" });
  await page.getByRole("link", { name: "本页公式", exact: true }).click();
  assert.match(await page.locator(":target").innerText(), /计算均值/);
  await page.getByRole("link", { name: "误差说明", exact: true }).click();
  await imagesLoaded(page, 3);
  assert.equal(decodeURIComponent(new URL(page.url()).hash), "#误差-2");
  assert.equal(await page.locator(":target").textContent(), "误差");
  assert.equal(await page.locator(".mq-snapshot").count(), 0);
  assert.ok(requests.every(request => request.startsWith("file:") || request.startsWith("data:")), requests);
  await offline.close();
}

(async () => {
  const server = spawn(view, ["--marqdo-bin", wrapper, project, "--port", "0", "--no-open"], {
    stdio: ["ignore", "ignore", "pipe"],
  });
  let browser;
  try {
    const url = await awaitUrl(server);
    browser = await chromium.launch(process.env.CHROMIUM_BIN ? { executablePath: process.env.CHROMIUM_BIN } : { channel: 'chromium' });
    console.log("Chromium " + browser.version());
    const context = await browser.newContext({ viewport: { width: 1480, height: 960 }, acceptDownloads: true });
    const page = await context.newPage();
    const external = [];
    const errors = [];
    page.on("request", request => {
      if (!request.url().startsWith(url) && !request.url().startsWith("data:") &&
          !request.url().startsWith("blob:")) external.push(request.url());
    });
    page.on("pageerror", error => errors.push(String(error)));
    await page.goto(url);
    await imagesLoaded(page, 1);
    assert.equal(await page.locator("math mfrac").count(), 1);

    // Each reference is presented as its original anchor plus a separate note
    // anchor. The note must keep the sanitized destination so the visual rail
    // can never send a click somewhere the source anchor would not.
    const referenceSite = (name) => page.locator(".mq-reference-site").filter({
      has: page.locator(".mq-reference-source", { hasText: name }),
    });
    const noteLabel = async (note) =>
      ((await note.getAttribute("aria-label")) || (await note.innerText())).trim();
    const samePageSite = referenceSite("本页公式");
    const crossDocSite = referenceSite("误差说明");
    assert.equal(await samePageSite.count(), 1);
    assert.equal(await crossDocSite.count(), 1);
    const samePageSource = samePageSite.locator(".mq-reference-source");
    const samePageNote = samePageSite.locator("a.mq-reference-note");
    const crossDocSource = crossDocSite.locator(".mq-reference-source");
    const crossDocNote = crossDocSite.locator("a.mq-reference-note");
    assert.equal(await samePageNote.count(), 1);
    assert.equal(await crossDocNote.count(), 1);
    for (const [source, note] of [[samePageSource, samePageNote], [crossDocSource, crossDocNote]]) {
      assert.equal(await note.getAttribute("href"), await source.getAttribute("href"));
      assert.equal(await note.evaluate(node => node.href), await source.evaluate(node => node.href));
    }
    assert.match(await samePageNote.getAttribute("href"), /^#/);
    assert.equal(decodeURIComponent(new URL(await samePageNote.evaluate(node => node.href)).hash), "#计算均值");
    const crossDocHref = new URL(await crossDocNote.evaluate(node => node.href));
    assert.equal(crossDocHref.pathname, "/file");
    assert.equal(crossDocHref.searchParams.get("path"), "docs/explanation.mq.md");
    assert.equal(decodeURIComponent(crossDocHref.hash), "#误差-2");
    const samePageLabel = await noteLabel(samePageNote);
    const crossDocLabel = await noteLabel(crossDocNote);
    assert.ok(samePageLabel.includes("计算均值"), samePageLabel);
    assert.ok(crossDocLabel.includes("误差"), crossDocLabel);

    const samePageConnector = page.locator(
      'svg g[data-connector-for][data-reference-target="计算均值"]');
    await samePageConnector.first().waitFor({ state: "attached" });
    assert.equal(await samePageConnector.count(), 1);
    assert.notEqual(await samePageConnector.getAttribute("data-connector-for"), null);
    assert.notEqual(await samePageSite.getAttribute("data-note-rail"), null);
    assert.notEqual(await crossDocSite.getAttribute("data-note-rail"), null);
    const route = samePageConnector.locator("path.mq-reference-route");
    assert.equal(await route.count(), 1);
    const points = await route.evaluate(routePath => {
      const matrix = routePath.getScreenCTM();
      const start = routePath.getPointAtLength(0).matrixTransform(matrix);
      const end = routePath.getPointAtLength(routePath.getTotalLength()).matrixTransform(matrix);
      return {
        start: { x: start.x, y: start.y },
        end: { x: end.x, y: end.y },
        length: routePath.getTotalLength(),
      };
    });
    const noteBox = await samePageNote.boundingBox();
    const headingBox = await page.locator("h2[id=计算均值]").boundingBox();
    assert.ok(noteBox && headingBox);
    const boxDistance = (point, box) => Math.hypot(
      Math.max(box.x - point.x, 0, point.x - box.x - box.width),
      Math.max(box.y - point.y, 0, point.y - box.y - box.height));
    assert.ok(points.length > 1, JSON.stringify(points));
    assert.ok(boxDistance(points.start, noteBox) < boxDistance(points.start, headingBox),
      JSON.stringify({ points, noteBox, headingBox }));
    assert.ok(boxDistance(points.end, headingBox) < boxDistance(points.end, noteBox),
      JSON.stringify({ points, noteBox, headingBox }));

    // The note itself, not the source anchor, drives at least one navigation.
    await samePageNote.click();
    assert.match(await page.locator(":target").innerText(), /计算均值/);
    const samePage = page.getByRole("link", { name: "本页公式", exact: true });
    assert.equal(await samePage.getAttribute("data-reference-state"), "resolved");
    assert.match(await samePage.getAttribute("href"), /^#/);
    await samePage.click();
    assert.match(await page.locator(":target").innerText(), /计算均值/);
    await page.getByRole("link", { name: "误差说明", exact: true }).click();
    await imagesLoaded(page, 3);
    assert.equal(await page.locator(":target").textContent(), "误差");
    assert.equal(decodeURIComponent(new URL(page.url()).hash), "#误差-2");
    const backlink = page.getByRole("link", { name: /^返回计算均值/ });
    assert.equal(await backlink.getAttribute("data-reference-state"), "not_loaded");
    await backlink.click();
    assert.match(await page.locator(":target").innerText(), /计算均值/);
    assert.equal(fs.existsSync(runCount), false);

    await page.locator("h2[id=计算均值] [data-action=call-function]").click();
    await page.locator("[data-param-name=a]").fill("3");
    assert.equal(fs.existsSync(runCount), false);
    await page.locator(".mq-function-interaction:visible [data-action=prepare-function]").click();
    await page.locator("[data-action=run-confirm]").click();
    const result = page.locator(".mq-result-slot #mq-run-panel");
    await result.locator("[data-action=export-result]").waitFor();
    assert.equal(await result.getAttribute("data-run-state"), "succeeded");
    assert.equal(await result.locator("#mq-run-summary .mq-result-value code").innerText(), "4.0");
    assert.equal(fs.readFileSync(runCount, "utf8"), "call\n");
    await result.scrollIntoViewIfNeeded();
    await screenshot(page, "live-result.png");

    await result.locator("[data-action=export-result]").click();
    assert.equal(await page.locator("#mq-export-download").isDisabled(), true);
    assert.equal(await page.locator("#mq-export-fields [name=arguments]").isChecked(), false);
    assert.equal(await page.locator("#mq-export-fields [name=stdout]").isChecked(), false);
    await screenshot(page, "export-preview.png");
    await page.keyboard.press("Escape");
    assert.equal(await page.locator("#mq-dialog-export").isVisible(), false);
    await result.locator("[data-action=export-result]").click();
    await page.locator("#mq-export-confirm").check();
    const downloading = page.waitForEvent("download");
    await page.locator("#mq-export-download").click();
    const download = await downloading;
    assert.equal(fs.readFileSync(runCount, "utf8"), "call\n");
    const zip = path.join(temp, "snapshot.zip");
    await download.saveAs(zip);
    const extracted = path.join(temp, "offline");
    execFileSync("python3", ["-m", "zipfile", "-e", zip, extracted]);

    await page.locator("h2[id=write_output] [data-action=call-function]").click();
    await page.locator('.mq-function-interaction[data-function-for$=".write_output"] [data-action=prepare-function]').click();
    await page.locator("[data-action=run-confirm]").click();
    await page.locator("#mq-run-stdout").waitFor();
    assert.equal(await result.getAttribute("data-run-state"), "running");
    assert.equal((await page.locator("#mq-run-stdout").innerText()).trim(), "4");
    await page.locator("[data-action=export-result]").waitFor();
    assert.equal(fs.readFileSync(runCount, "utf8"), "call\ncall\n");

    // The same public interface with a different implementation invalidates
    // the old confirmation. Only a new explicit call may render a new result.
    const average = page.locator('h2[id=计算均值] [data-action=call-function]');
    const averageForm = page.locator('.mq-function-interaction[data-function-for$=".计算均值"]');
    const entry = path.join(project, "index.mq.md");
    const oldAnalysis = await page.locator("body").getAttribute("data-analysis-digest");
    await average.click();
    await averageForm.locator("[data-param-name=a]").fill("3");
    await averageForm.locator("[data-action=prepare-function]").click();
    const original = fs.readFileSync(entry, "utf8");
    const replacement = original.replace("return (a + b) / 2", "return (a + b) * 0.5");
    assert.notEqual(replacement, original);
    fs.writeFileSync(entry, replacement);
    await page.locator("[data-action=run-confirm]").click();
    await page.locator("#mq-run-status", { hasText: "运行未启动（409）" }).waitFor();
    assert.equal(fs.readFileSync(runCount, "utf8"), "call\ncall\n");
    assert.equal(await result.count(), 0);
    await screenshot(page, "stale-confirmation.png");
    await page.reload();
    assert.notEqual(await page.locator("body").getAttribute("data-analysis-digest"), oldAnalysis);
    assert.equal(await page.locator("#mq-run-panel").isVisible(), false);
    await average.click();
    await averageForm.locator("[data-param-name=a]").fill("3");
    await averageForm.locator("[data-action=prepare-function]").click();
    await page.locator("[data-action=run-confirm]").click();
    await result.locator("[data-action=export-result]").waitFor();
    assert.equal(await result.locator(".mq-result-value code").innerText(), "4.0");
    assert.equal(fs.readFileSync(runCount, "utf8"), "call\ncall\ncall\n");

    const firstName = "示例甲.collect";
    const secondName = "示例乙.collect";
    const callFunction = (name) => page.locator(`.mq-document [data-function-id$="::${name}"]`);
    const formFor = (name) => page.locator(`.mq-function-interaction[data-function-for$="::${name}"]`);
    const prepare = async (name, cliName = name) => {
      await formFor(name).locator("[data-action=prepare-function]").click();
      assert.ok((await page.locator("#mq-run-command").innerText()).includes(cliName));
      await page.locator("[data-action=run-confirm]").click();
      await result.locator("[data-action=export-result]").waitFor();
    };
    await callFunction(firstName).click();
    const enabled = formFor(firstName).locator("[data-param-name=enabled]");
    await enabled.selectOption("false");
    await prepare(firstName);
    const typed = result.locator(".mq-result-value");
    assert.equal(await typed.locator("dl > dd").first().innerText(), "false");
    assert.equal(await typed.locator("ol li").first().innerText(), "9007199254740993");
    assert.equal(await typed.locator("ol li").last().innerText(), "<img src='https://example.invalid/img.png'>");
    assert.equal(await typed.locator("img").count(), 0);
    await enabled.selectOption("");
    await prepare(firstName);
    assert.equal(await typed.locator("dl > dd").first().innerText(), "true");
    await callFunction(secondName).click();
    assert.equal(await formFor(secondName).locator("[data-param-name]").count(), 0);
    await prepare(secondName);
    assert.equal(await typed.locator("code").innerText(), "2");

    const pointer = "示例甲.collect_ref";
    await callFunction(pointer).click();
    await prepare(pointer, "collect_ref");
    const reference = typed.getByRole("link");
    assert.match(await reference.innerText(), /示例甲\.collect$/);
    const fragment = await reference.getAttribute("href");
    assert.match(fragment, /^#mq-h-[0-9a-f]+-[0-9a-f]+$/);
    assert.equal(await page.locator(fragment).count(), 1);
    await reference.click();
    assert.equal(new URL(page.url()).hash, fragment);
    assert.equal(fs.readFileSync(runCount, "utf8"), "call\n".repeat(7));

    assert.deepEqual(external, []);
    assert.deepEqual(errors, []);

    const mobile = await context.newPage();
    await mobile.setViewportSize({ width: 390, height: 844 });
    await mobile.goto(url);
    await imagesLoaded(mobile, 1);
    assert.equal(await mobile.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    // Narrow layouts keep the source anchors readable but do not reserve a
    // note rail or draw connectors outside the reading column.
    assert.equal(await mobile.locator(".mq-reference-site[data-note-rail]").count(), 0);
    assert.equal(await mobile.locator("svg g[data-reference-target]").count(), 0);
    assert.equal(await mobile.locator(".mq-reference-source", { hasText: "本页公式" }).isVisible(), true);
    assert.equal(await mobile.locator("a.mq-reference-note").first().isVisible(), true);
    await screenshot(mobile, "mobile-reader.png");
    await context.close();
    server.kill();
    await verifyOffline(browser, pathToFileURL(path.join(extracted, "index.html")).href);
    console.log("Live media, anchors, stale confirmation, qualified calls, structured results and offline ZIP: PASS");
  } finally {
    if (browser) await browser.close();
    server.kill();
    fs.rmSync(temp, { recursive: true, force: true });
  }
})().catch(error => { console.error(error); process.exitCode = 1; });
