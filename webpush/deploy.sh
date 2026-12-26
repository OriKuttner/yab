#!/bin/bash
set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REMOTE="vector@vector.heliconbooks.com"

echo "Compiling server.of..."
omniflux "$SCRIPT_DIR/server.of" --compile-only

echo "Uploading pushserver to $REMOTE..."
scp "$SCRIPT_DIR/server" "$REMOTE:~/pushserver"

echo "Restarting pushserver with pm2..."
ssh "$REMOTE" "chmod +x ~/pushserver && (pm2 restart pushserver || pm2 start ~/pushserver --name pushserver)"

echo "Deploy complete!"
