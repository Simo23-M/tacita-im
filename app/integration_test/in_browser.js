// The browser of in_browser_test.dart.
//
//   node in_browser.js <page> <folder>
//
// It looks at the page as those who cannot see it do: by the names of what is on it.

const fs = require('node:fs');
const path = require('node:path');
const { chromium } = require('playwright-core');

const [address, folder] = process.argv.slice(2);
const say = (name, text = '') => {
  fs.writeFileSync(path.join(folder, `${name}.new`), text);
  fs.renameSync(path.join(folder, `${name}.new`), path.join(folder, name));
};

async function main() {
  const browser = await chromium.launch({ channel: process.env.BROWSER_CHANNEL });
  const page = await browser.newPage({ viewport: { width: 1000, height: 760 } });
  const look = (name) => page.screenshot({ path: path.join(folder, `${name}.png`) });
  page.setDefaultTimeout(30_000);

  // The page must ask nobody but its relay, and do nothing that its rules forbid.
  const wrong = [];
  const here = new URL(address).host;
  page.on('request', (request) => {
    const url = new URL(request.url());
    if (!['blob:', 'data:'].includes(url.protocol) && url.host !== here) {
      wrong.push(`asked ${url}`);
    }
  });
  page.on('requestfailed', (request) => wrong.push(`failed ${request.url()}`));
  page.on('pageerror', (error) => wrong.push(`error ${error}`));
  page.on('console', (message) => {
    // Playwright stands in the middle of the line that is cut below, and writes on it.
    const ours = !message.text().startsWith('WebSocket is already in CLOSING');
    if (message.type() === 'error' && ours) wrong.push(`console ${message.text()}`);
  });
  let cut;
  await page.routeWebSocket(/\/browser\//, (socket) => {
    const relay = socket.connectToServer();
    cut = () => {
      relay.close();
      socket.close();
    };
  });
  await page.addInitScript(() => {
    navigator.clipboard.writeText = async (text) => { window.copied = text; };
  });

  const text = (words) => page.waitForFunction((words) => {
    const root = document.querySelector('flt-semantics-host');
    return root?.textContent.includes(words) || root?.querySelector(`[aria-label*="${words}"]`);
  }, words);
  // As a mouse does, by where it is: what is above only exists for screen readers.
  const press = (name) => page.getByRole('button', { name, disabled: false }).first()
    .click({ force: true });
  const write = async (words) => {
    // The field is beside its button. There may be a hidden one with the same name.
    // Neither has a place while the screen is being drawn again.
    let send = null;
    while (!send) send = await page.getByRole('button', { name: 'Send' }).first().boundingBox();
    await page.mouse.click(send.x - 100, send.y + send.height / 2);
    await page.waitForTimeout(200);
    await page.keyboard.type(words);
    await press('Send');
  };

  try {
    await page.goto(address);
    await page.locator('flt-semantics-placeholder').dispatchEvent('click');
    await press('Copy the code');
    await text('Your chats, in this browser');
    await look('code');
    say('code', await page.evaluate(() => window.copied));

    // The chats of the device, and the one with Bob. Before that the app is still being built.
    await page.getByRole('button', { name: /Bob/ }).first().click({ timeout: 15 * 60_000 });
    await text('hello from Bob');
    await text('the sea');
    await page.waitForTimeout(1500);
    await look('chat');
    await press('Play');
    await page.waitForTimeout(500);
    await look('voice');

    // A video. Not every build of Chromium has the decoder.
    await press('Video');
    if (await page.evaluate(() => document.createElement('video').canPlayType('video/mp4; codecs="avc1.42E01E"'))) {
      await page.waitForFunction(() => {
        const find = (root) => [...root.querySelectorAll('*')].flatMap((it) =>
          it.localName === 'video' ? [it] : it.shadowRoot ? find(it.shadowRoot) : []);
        return find(document).some((video) => video.currentTime > 0.1);
      });
      say('film');
    } else {
      await text('This browser cannot play it');
    }
    await look('film');
    await press('Back');

    // A photo that can be opened once.
    await press('Open the photo');
    await page.waitForTimeout(1500);
    await look('once');
    await press('Back');
    await text('Photo opened');

    await write('written in the page');
    await text('I read you');

    const chooser = page.waitForEvent('filechooser');
    await press('Attach');
    await page.getByText('Photo, GIF or video').first().click();
    // Larger than what usually leaves.
    const large = await page.evaluate(() => {
      const canvas = document.createElement('canvas');
      [canvas.width, canvas.height] = [3000, 2000];
      const pen = canvas.getContext('2d');
      const colours = pen.createLinearGradient(0, 0, 3000, 2000);
      colours.addColorStop(0, '#f0a030');
      colours.addColorStop(1, '#3050a0');
      pen.fillStyle = colours;
      pen.fillRect(0, 0, 3000, 2000);
      return canvas.toDataURL('image/png').split(',')[1];
    });
    const buffer = Buffer.from(large, 'base64');
    await (await chooser).setFiles({ name: 'large.png', mimeType: 'image/png', buffer });
    await text('2048 × 1365');
    await look('smaller');
    await page.getByText('Full resolution').click({ force: true });
    await text('3000 × 2000');
    await look('whole');
    await press('Send');
    await look('sent');

    // The line falls, and comes back by itself with what has happened meanwhile.
    cut();
    // The photo leaves all the same, and only then is there somewhere to write.
    await page.getByRole('button', { name: 'Attach', disabled: false }).first()
      .waitFor({ state: 'attached' });
    cut();
    await write('after the fall');
    await text('I read this too');

    // As narrow as a phone, and at night.
    await page.emulateMedia({ colorScheme: 'dark' });
    await page.setViewportSize({ width: 390, height: 760 });
    await page.waitForTimeout(500);
    await look('narrow');
    say('done');
    await text('Disconnected');
    await look('end');
    if (wrong.length) throw new Error(wrong.join('\n'));
    say('closed');
  } catch (error) {
    await look('failure');
    fs.writeFileSync(
      path.join(folder, 'page.html'),
      await page.evaluate(() => document.querySelector('flt-semantics-host')?.outerHTML ?? ''),
    );
    console.error(wrong.join('\n'));
    throw error;
  } finally {
    await browser.close();
  }
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
