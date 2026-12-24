// Serves a built Combat Lab page (cargo xtask lab) to a browser on this machine, with the policy the
// website sends for the Lab's address.
const fs = require('node:fs');
const http = require('node:http');
const path = require('node:path');

// What the website sends for the Lab's address.
const POLICY =
  "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; style-src-attr 'unsafe-inline'; " +
  "font-src 'self'; img-src 'self' data: blob:; connect-src 'self'; frame-ancestors 'none'; base-uri 'self'; form-action 'none'";
const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript',
  '.css': 'text/css',
  '.json': 'application/json',
  '.wasm': 'application/wasm',
  '.png': 'image/png',
  '.jpg': 'image/jpeg',
  '.svg': 'image/svg+xml',
  '.woff2': 'font/woff2',
};

/** Serve `root` on a free port. A file posted to it is kept in `kept`. */
async function serve(root, kept = '') {
  const server = http.createServer((request, response) => {
    if (kept && request.method === 'POST') {
      const name = path.basename(new URL(request.url, 'http://lab').pathname);
      request.pipe(fs.createWriteStream(path.join(kept, name))).on('finish', () => response.writeHead(204).end());
      return;
    }
    const name = decodeURIComponent(new URL(request.url, 'http://lab').pathname);
    const file = path.join(root, name === '/' ? 'index.html' : name);
    if (!file.startsWith(root + path.sep) || !fs.existsSync(file) || !fs.statSync(file).isFile()) {
      response.writeHead(404).end();
      return;
    }
    response.writeHead(200, {
      'Content-Type': TYPES[path.extname(file)] || 'application/octet-stream',
      'Content-Security-Policy': POLICY,
    });
    fs.createReadStream(file).pipe(response);
  });

  await new Promise((resolve) => server.listen(0, '127.0.0.1', () => resolve(undefined)));
  const { port } = /** @type {import('node:net').AddressInfo} */ (server.address());
  const close = () => {
    server.close();
    server.closeAllConnections();
  };
  return { origin: `http://127.0.0.1:${port}`, close };
}

module.exports = { POLICY, serve };
