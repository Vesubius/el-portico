// Capturas de la guía de uso con datos sintéticos desechables.
//
// Este script NO forma parte del frontend empaquetado (src-tauri/tauri.conf.json
// solo incluye ../web). Sirve web/index.html en un servidor local e inyecta un
// puente de navegador simulado (window.__TAURI__.core.invoke) únicamente en la
// respuesta HTTP de este proceso. No toca la app nativa, Firebase, el diario
// local ni ninguna cuenta real. El perfil de Chromium es temporal y se elimina.
//
// Uso: node docs/tools/capture-screenshots.mjs

import http from 'node:http';
import { spawn } from 'node:child_process';
import { mkdir, mkdtemp, readFile, rm, stat, writeFile } from 'node:fs/promises';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(scriptDir, '../..');
const webRoot = path.join(repoRoot, 'web');
const imagesDir = path.join(repoRoot, 'docs/images');
const chromiumBinary = process.env.CHROMIUM_BIN || '/usr/bin/chromium';
const viewport = { width: 1280, height: 900 };

const fixtureBridge = `(() => {
  'use strict';
  const params = new URLSearchParams(location.search);
  const scenario = params.get('scenario') || 'normal';
  const state = {
    signedIn: true,
    unlocked: scenario !== 'bloqueado',
    email: 'demo.sintetica@ejemplo.invalid',
    pauseSeconds: scenario === 'espera' ? 1 : 30,
    books: [
      { id: 'sombra', name: 'Mi Sombra' },
      { id: 'virtud', name: 'Mi Virtud' },
      { id: 'superyo', name: 'Mi Super Yo' },
    ],
  };
  const entries = {
    sombra: [
      {
        id: 'sintetica-sombra-1',
        createdAt: '2026-03-12T09:15:00.000Z',
        outside: 'La reunión se retrasó y cambió el orden del día.',
        inside: 'Puedo ordenar lo urgente, avisar a tiempo y dejar el resto para mañana.',
      },
      {
        id: 'sintetica-sombra-2',
        createdAt: '2026-03-13T21:40:00.000Z',
        outside: 'Recibí una crítica que no esperaba.',
        inside: 'Puedo escuchar completa, separar lo cierto del tono y responder con calma.',
      },
    ],
    virtud: [
      {
        id: 'sintetica-virtud-1',
        createdAt: '2026-03-11T18:05:00.000Z',
        outside: 'Nadie vio que terminé la tarea que venía postergando.',
        inside: 'Puedo reconocer el esfuerzo sin convertirlo en exhibición.',
      },
    ],
    superyo: [
      {
        id: 'sintetica-superyo-1',
        createdAt: '2026-03-10T08:30:00.000Z',
        outside: 'El futuro no me da garantías sobre el resultado.',
        inside: 'Puedo elegir el próximo paso que quiero defender, aunque no sepa cómo termina.',
      },
    ],
  };
  const drafts = new Map();
  const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  async function journal(action, payload) {
    await wait(20);
    switch (action) {
      case 'state':
        return JSON.parse(JSON.stringify(state));
      case 'sync':
        return {};
      case 'has_draft': {
        const list = drafts.get(payload.bookId) || [];
        return { hasDraft: list.length > 0 };
      }
      case 'list_entries':
        return { entries: (entries[payload.bookId] || []).map((entry) => ({ ...entry })) };
      case 'rename_book': {
        const book = state.books.find((item) => item.id === payload.bookId);
        if (!book) throw new Error('Libro inexistente en el fixture sintético.');
        book.name = String(payload.name || '').trim();
        return {};
      }
      case 'set_pause':
        state.pauseSeconds = Number(payload.seconds);
        return {};
      case 'stash': {
        if (scenario === 'espera') await wait(10000);
        const list = drafts.get(payload.bookId) || [];
        if (!list.some((fragment) => fragment.fragmentId === payload.fragmentId)) {
          list.push({
            fragmentId: payload.fragmentId,
            outside: String(payload.outside || ''),
            inside: String(payload.inside || ''),
          });
        }
        drafts.set(payload.bookId, list);
        return {};
      }
      case 'seal_now': {
        const list = drafts.get(payload.bookId) || [];
        if (!list.some((fragment) => fragment.fragmentId === payload.fragmentId)) {
          list.push({
            fragmentId: payload.fragmentId,
            outside: String(payload.outside || ''),
            inside: String(payload.inside || ''),
          });
        }
        const join = (field) => {
          const parts = list.map((fragment) => fragment[field]).filter((text) => text.trim());
          return parts.length ? parts.join('\\n\\n') : 'Sin anotar.';
        };
        entries[payload.bookId] = entries[payload.bookId] || [];
        entries[payload.bookId].push({
          id: 'sintetica-sellada-' + entries[payload.bookId].length,
          createdAt: new Date().toISOString(),
          outside: join('outside'),
          inside: join('inside'),
        });
        drafts.delete(payload.bookId);
        return {};
      }
      case 'create_key':
        return { recoveryKey: 'epk1_EJEMPLO-SINTETICO-NO-USAR-000000000000000000000000' };
      case 'unlock':
        state.unlocked = true;
        return {};
      case 'sign_in':
      case 'sign_up':
        state.signedIn = true;
        return {};
      default:
        throw new Error('Acción no implementada en el fixture de capturas: ' + action);
    }
  }
  window.__TAURI__ = {
    core: {
      invoke(command, args) {
        if (command !== 'journal') {
          return Promise.reject(new Error('Comando no soportado en el fixture de capturas.'));
        }
        return journal(args.action, args.payload || {});
      },
    },
  };
})();
`;

const mimeTypes = {
  '.html': 'text/html; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.mjs': 'application/javascript; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.png': 'image/png',
  '.svg': 'image/svg+xml',
};

function startServer() {
  const server = http.createServer(async (request, response) => {
    try {
      const url = new URL(request.url, 'http://127.0.0.1');
      if (url.pathname === '/__fixture__/bridge.js') {
        response.writeHead(200, { 'content-type': mimeTypes['.js'], 'cache-control': 'no-store' });
        response.end(fixtureBridge);
        return;
      }
      if (url.pathname === '/' || url.pathname === '/index.html') {
        const html = await readFile(path.join(webRoot, 'index.html'), 'utf8');
        const injected = html.replace(
          '<script type="module" src="./js/app.js"></script>',
          '<script src="/__fixture__/bridge.js"></script>\n  <script type="module" src="./js/app.js"></script>',
        );
        if (injected === html) throw new Error('No se encontró el script de la app para inyectar el fixture.');
        response.writeHead(200, { 'content-type': mimeTypes['.html'], 'cache-control': 'no-store' });
        response.end(injected);
        return;
      }
      const relative = decodeURIComponent(url.pathname).replace(/^\/+/, '');
      const filePath = path.resolve(webRoot, relative);
      if (!filePath.startsWith(webRoot + path.sep)) {
        response.writeHead(404);
        response.end('No encontrado');
        return;
      }
      const info = await stat(filePath);
      if (!info.isFile()) {
        response.writeHead(404);
        response.end('No encontrado');
        return;
      }
      const extension = path.extname(filePath);
      const body = await readFile(filePath);
      response.writeHead(200, {
        'content-type': mimeTypes[extension] || 'application/octet-stream',
        'cache-control': 'no-store',
      });
      response.end(body);
    } catch {
      response.writeHead(404);
      response.end('No encontrado');
    }
  });
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => resolve(server));
  });
}

const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

async function waitForDebugger(port) {
  for (let attempt = 0; attempt < 120; attempt += 1) {
    try {
      const response = await fetch(`http://127.0.0.1:${port}/json/list`);
      if (response.ok) {
        const targets = await response.json();
        const page = targets.find((target) => target.type === 'page' && target.webSocketDebuggerUrl);
        if (page) return page;
      }
    } catch {
      // Chromium still starting.
    }
    await delay(100);
  }
  throw new Error('Chromium no expuso el endpoint de depuración.');
}

class CdpClient {
  constructor(wsUrl) {
    this.wsUrl = wsUrl;
    this.id = 0;
    this.pending = new Map();
  }

  async connect() {
    this.ws = new WebSocket(this.wsUrl);
    await new Promise((resolve, reject) => {
      this.ws.addEventListener('open', resolve, { once: true });
      this.ws.addEventListener('error', () => reject(new Error('No se pudo conectar a CDP.')), { once: true });
    });
    this.ws.addEventListener('message', (event) => {
      const message = JSON.parse(event.data);
      if (!message.id) return;
      const pending = this.pending.get(message.id);
      if (!pending) return;
      this.pending.delete(message.id);
      if (message.error) pending.reject(new Error(message.error.message || 'Error CDP'));
      else pending.resolve(message.result);
    });
  }

  send(method, params = {}) {
    const id = this.id + 1;
    this.id = id;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify({ id, method, params }));
    });
  }

  close() {
    try {
      this.ws.close();
    } catch {
      // ignore
    }
  }
}

async function main() {
  await mkdir(imagesDir, { recursive: true });
  const server = await startServer();
  const port = server.address().port;
  const baseUrl = `http://127.0.0.1:${port}`;
  const profileDir = await mkdtemp(path.join(os.tmpdir(), 'el-portico-shots-'));
  const debugPort = 9400 + Math.floor(Math.random() * 400);
  const chrome = spawn(
    chromiumBinary,
    [
      '--headless=new',
      '--no-sandbox',
      '--disable-gpu',
      '--hide-scrollbars',
      '--disable-background-networking',
      '--disable-component-update',
      '--disable-default-apps',
      '--disable-extensions',
      '--disable-sync',
      '--no-first-run',
      '--no-default-browser-check',
      '--no-proxy-server',
      '--host-resolver-rules=MAP * 0.0.0.0, EXCLUDE 127.0.0.1',
      `--user-data-dir=${profileDir}`,
      `--remote-debugging-port=${debugPort}`,
      `--window-size=${viewport.width},${viewport.height}`,
      'about:blank',
    ],
    { stdio: ['ignore', 'ignore', 'pipe'] },
  );
  let chromeStderr = '';
  chrome.stderr.on('data', (chunk) => {
    chromeStderr += chunk.toString();
  });

  let cdp;
  try {
    const target = await waitForDebugger(debugPort);
    cdp = new CdpClient(target.webSocketDebuggerUrl);
    await cdp.connect();
    await cdp.send('Page.enable');
    await cdp.send('Runtime.enable');
    await cdp.send('Emulation.setDeviceMetricsOverride', {
      width: viewport.width,
      height: viewport.height,
      deviceScaleFactor: 1,
      mobile: false,
    });

    const evaluate = async (expression) => {
      const response = await cdp.send('Runtime.evaluate', {
        expression,
        awaitPromise: true,
        returnByValue: true,
      });
      if (response.exceptionDetails) {
        throw new Error(response.exceptionDetails.text || 'Excepción en la página');
      }
      return response.result.value;
    };

    const waitFor = async (expression, label, timeout = 7000) => {
      const started = Date.now();
      for (;;) {
        const value = await evaluate(expression);
        if (value) return value;
        if (Date.now() - started > timeout) throw new Error(`Timeout esperando: ${label}`);
        await delay(80);
      }
    };

    const navigate = async (url) => {
      await cdp.send('Page.navigate', { url });
      await waitFor(`document.readyState === 'complete'`, 'documento cargado');
      await waitFor(`document.querySelector('#boot-screen') && document.querySelector('#boot-screen').hidden`, 'fin de boot');
    };

    const capture = async (fileName) => {
      await evaluate(
        `(async () => { window.scrollTo(0, 0); if (document.fonts && document.fonts.ready) await document.fonts.ready; return true; })()`,
      );
      await delay(150);
      const metrics = await cdp.send('Page.getLayoutMetrics');
      const content = metrics.cssContentSize || metrics.contentSize;
      const width = Math.max(viewport.width, Math.ceil(content.width));
      const height = Math.max(viewport.height, Math.ceil(content.height));
      const shot = await cdp.send('Page.captureScreenshot', {
        format: 'png',
        fromSurface: true,
        captureBeyondViewport: true,
        clip: { x: 0, y: 0, width, height, scale: 1 },
      });
      const filePath = path.join(imagesDir, fileName);
      await writeFile(filePath, Buffer.from(shot.data, 'base64'));
      console.log(`captura: ${path.relative(repoRoot, filePath)} (${width}x${height})`);
    };

    const enterBook = async (bookId, expectedName) => {
      await evaluate(`document.querySelector('.bay[data-book="${bookId}"]').click();`);
      await waitFor(
        `document.querySelector('#book-label').textContent === ${JSON.stringify(expectedName)} && document.querySelector('#page-status').textContent !== 'Cargando…'`,
        `libro ${expectedName}`,
      );
    };

    const verifyWriterHeading = async (expectedName) => {
      const heading = await evaluate(
        `document.querySelector('#writer-heading').textContent.replace(/\\s+/g, ' ').trim()`,
      );
      const label = await evaluate(`document.querySelector('#writer-book').textContent`);
      const insideHeading = await evaluate(`Boolean(document.querySelector('#writer-heading #writer-book'))`);
      const expected = `Escribiendo en: ${expectedName}`;
      if (heading !== expected || label !== expectedName || !insideHeading) {
        throw new Error(`Encabezado incorrecto: ${JSON.stringify({ heading, label, insideHeading, expected })}`);
      }
      console.log(`encabezado verificado: ${heading}`);
    };

    // 1. Lector con datos sintéticos y verificación de todos los nombres por defecto.
    await navigate(`${baseUrl}/index.html`);
    await waitFor(`!document.querySelector('#app-screen').hidden`, 'pantalla de la app');
    await waitFor(
      `document.querySelector('#book-label').textContent === 'Mi Sombra' && !document.querySelector('#nave-pages').hidden`,
      'entradas de Mi Sombra',
    );
    await capture('lector.png');

    const defaultBooks = [
      ['sombra', 'Mi Sombra'],
      ['virtud', 'Mi Virtud'],
      ['superyo', 'Mi Super Yo'],
    ];
    for (const [bookId, name] of defaultBooks) {
      await enterBook(bookId, name);
      await evaluate(`document.querySelector('#write-here').click();`);
      await waitFor(`!document.querySelector('#writer').hidden && document.querySelector('#writer-heading')`, `escritor ${name}`);
      await verifyWriterHeading(name);
      await evaluate(`document.querySelector('#leave-writer').click();`);
      await waitFor(`!document.querySelector('#reader').hidden`, `lector tras ${name}`);
    }

    // 2. Renombrar y verificar que el encabezado del escritor sigue el nombre nuevo.
    await enterBook('virtud', 'Mi Virtud');
    await evaluate(`document.querySelector('#rename-book').click();`);
    await waitFor(`!document.querySelector('#rename-modal').hidden`, 'modal de renombrar');
    await capture('renombrar.png');
    await evaluate(`(() => {
      const input = document.querySelector('#rename-input');
      input.value = 'Cuaderno de la tarde';
      document.querySelector('#rename-save').click();
    })();`);
    await waitFor(
      `document.querySelector('#rename-modal').hidden && document.querySelector('#book-label').textContent === 'Cuaderno de la tarde'`,
      'nombre renombrado',
    );
    await evaluate(`document.querySelector('#write-here').click();`);
    await waitFor(`!document.querySelector('#writer').hidden`, 'escritor renombrado');
    await verifyWriterHeading('Cuaderno de la tarde');
    await evaluate(`(() => {
      const set = (id, value) => {
        const field = document.querySelector(id);
        field.value = value;
        field.dispatchEvent(new Event('input', { bubbles: true }));
      };
      set('#outside-input', 'El día salió desordenado desde temprano.');
      set('#inside-input', 'Puedo elegir una primera acción concreta y sostener la calma que quiero ver en mí.');
    })();`);
    await waitFor(`!document.querySelector('#seal-now').disabled`, 'botón sellar habilitado');
    await capture('escritor.png');

    // 3. Vista de texto en espera con pausa de 1 s en el fixture (dato sintético).
    await navigate(`${baseUrl}/index.html?scenario=espera`);
    await waitFor(`!document.querySelector('#app-screen').hidden`, 'app escenario espera');
    await waitFor(`document.querySelector('#book-label').textContent === 'Mi Sombra'`, 'libro por defecto escenario espera');
    await evaluate(`document.querySelector('#write-here').click();`);
    await waitFor(`!document.querySelector('#writer').hidden`, 'escritor escenario espera');
    await evaluate(`(() => {
      const field = document.querySelector('#outside-input');
      field.value = 'Una pausa breve antes de responder.';
      field.dispatchEvent(new Event('input', { bubbles: true }));
    })();`);
    await waitFor(`!document.querySelector('#pending-draft').hidden`, 'texto en espera', 5000);
    const pendingCopy = await evaluate(`document.querySelector('#pending-outside').textContent`);
    if (pendingCopy !== 'Una pausa breve antes de responder.') {
      throw new Error(`Texto en espera inesperado: ${JSON.stringify(pendingCopy)}`);
    }
    await capture('en-espera.png');

    // 4. Recuperación de clave con clave sintética (cuenta bloqueada en el fixture).
    await navigate(`${baseUrl}/index.html?scenario=bloqueado`);
    await waitFor(`!document.querySelector('#unlock-screen').hidden`, 'pantalla de desbloqueo');
    await evaluate(`document.querySelector('#unlock-create-key-link').click();`);
    await evaluate(`document.querySelector('#unlock-create-key').click();`);
    await waitFor(`!document.querySelector('#recovery-kit-screen').hidden`, 'kit de recuperación');
    const recoveryKey = await evaluate(`document.querySelector('#recovery-key-output').textContent`);
    if (!recoveryKey.startsWith('epk1_EJEMPLO-SINTETICO')) {
      throw new Error('La captura de recuperación debe usar una clave sintética.');
    }
    await capture('recuperacion.png');

    console.log('capturas y verificaciones completadas con datos sintéticos.');
  } catch (error) {
    if (chromeStderr) console.error(chromeStderr.split('\n').slice(-12).join('\n'));
    throw error;
  } finally {
    if (cdp) cdp.close();
    try {
      chrome.kill('SIGTERM');
    } catch {
      // ignore
    }
    await new Promise((resolve) => {
      const timer = setTimeout(resolve, 1500);
      chrome.once('exit', () => {
        clearTimeout(timer);
        resolve();
      });
    });
    await new Promise((resolve) => server.close(resolve));
    await rm(profileDir, { recursive: true, force: true });
  }
}

main().catch((error) => {
  console.error(error.message || error);
  process.exitCode = 1;
});
