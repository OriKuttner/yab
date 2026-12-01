#!/usr/bin/env bash
set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PORT="${1:-3456}"

echo "Serving $DIR at http://localhost:$PORT"
node -e "
const http = require('http');
const fs = require('fs');
const path = require('path');
const root = process.argv[1];
const port = Number(process.argv[2]);
const mime = { '.html': 'text/html; charset=utf-8', '.txt': 'text/plain; charset=utf-8', '.svg': 'image/svg+xml', '.js': 'application/javascript', '.css': 'text/css' };
http.createServer((req, res) => {
  const [urlPath, query] = (req.url || '/').split('?');
  const filePath = path.join(root, urlPath === '/' ? 'index.html' : urlPath);
  fs.readFile(filePath, (err, data) => {
    if (err) { res.writeHead(404); res.end('Not found'); return; }
    const headers = { 'Content-Type': mime[path.extname(filePath)] || 'application/octet-stream' };
    if (query && query.includes('download=1')) {
      headers['Content-Disposition'] = 'attachment; filename=\"' + path.basename(filePath) + '\"';
    }
    res.writeHead(200, headers);
    res.end(data);
  });
}).listen(port, '127.0.0.1');
" "$DIR" "$PORT"
