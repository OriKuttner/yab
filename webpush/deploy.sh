#!/bin/bash
set -e

# ==============================================================================
# Server Setup / Migration Notes (for vector.heliconbooks.com)
# ==============================================================================
# 1. Create systemd service (/etc/systemd/system/pushserver.service) as root:
#    [Unit]
#    Description=OmniFlux Push & SSE Server
#    After=network.target redis.service
#    [Service]
#    User=vector
#    WorkingDirectory=/home/vector
#    ExecStart=/home/vector/pushserver
#    Restart=always
#    RestartSec=3
#    [Install]
#    WantedBy=multi-user.target
#
# 2. Allow 'vector' user to restart the service without password:
#    echo "vector ALL=(ALL) NOPASSWD: /bin/systemctl restart pushserver" > /etc/sudoers.d/pushserver
#    systemctl daemon-reload && systemctl enable pushserver
#
# 3. Apache VirtualHost (HTTPS) Reverse Proxy (requires mod_proxy & mod_proxy_http):
#    ProxyPreserveHost On
#    ProxyPass / http://127.0.0.1:3456/
#    ProxyPassReverse / http://127.0.0.1:3456/
# ==============================================================================

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REMOTE="vector@vector.heliconbooks.com"

echo "Compiling server.of..."
omniflux "$SCRIPT_DIR/server.of" --compile-only

echo "Uploading pushserver to $REMOTE..."
scp "$SCRIPT_DIR/server" "$REMOTE:~/pushserver"

echo "Restarting pushserver service..."
ssh "$REMOTE" "chmod +x ~/pushserver && sudo systemctl restart pushserver"

echo "Deploy complete!"
