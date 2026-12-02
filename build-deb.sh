#!/usr/bin/env bash
set -e

# Ensure supported Node.js version is in PATH (if available)
if [ -d "$HOME/.nvm/versions/node/v22.23.5/bin" ]; then
    export PATH="$HOME/.nvm/versions/node/v22.23.5/bin:$PATH"
fi

PROJECT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$PROJECT_DIR"

echo "=== YAB (Vector Browser) Release & Packaging Script ==="

# 1. Read current version from src-tauri/tauri.conf.json
TAURI_CONF="$PROJECT_DIR/src-tauri/tauri.conf.json"
PACKAGE_JSON="$PROJECT_DIR/package.json"
CARGO_TOML="$PROJECT_DIR/src-tauri/Cargo.toml"

CURRENT_VERSION=$(node -e "console.log(require('./src-tauri/tauri.conf.json').version)")
echo "Current version: $CURRENT_VERSION"

# Split version parts (major.minor.patch)
IFS='.' read -r MAJOR MINOR PATCH <<< "$CURRENT_VERSION"
NEW_PATCH=$((PATCH + 1))
NEW_VERSION="${MAJOR}.${MINOR}.${NEW_PATCH}"

echo "Bumping patch version: $CURRENT_VERSION -> $NEW_VERSION"

# Update src-tauri/tauri.conf.json
node -e "
const fs = require('fs');
const file = '$TAURI_CONF';
const data = JSON.parse(fs.readFileSync(file, 'utf8'));
data.version = '$NEW_VERSION';
fs.writeFileSync(file, JSON.stringify(data, null, 2) + '\n');
"

# Update package.json
node -e "
const fs = require('fs');
const file = '$PACKAGE_JSON';
const data = JSON.parse(fs.readFileSync(file, 'utf8'));
data.version = '$NEW_VERSION';
fs.writeFileSync(file, JSON.stringify(data, null, 2) + '\n');
"

# Update src-tauri/Cargo.toml
sed -i -E "s/^version = \"[0-9]+\.[0-9]+\.[0-9]+\"/version = \"$NEW_VERSION\"/" "$CARGO_TOML"

echo "Version updated in tauri.conf.json, package.json, and Cargo.toml."

# 2. Build Frontend
echo "Building Angular Frontend..."
npm run build

# 3. Build Tauri Debian bundle
echo "Building Tauri Debian package (this may take a moment)..."
npx tauri build --bundles deb

# 4. Copy generated deb package to project root as yab.deb
DEB_FILE=$(find "$PROJECT_DIR/src-tauri/target/release/bundle/deb" -name "*.deb" -type f -printf '%T@ %p\n' 2>/dev/null | sort -n | tail -1 | cut -f2- -d" ")

if [ -n "$DEB_FILE" ] && [ -f "$DEB_FILE" ]; then
    cp -v "$DEB_FILE" "$PROJECT_DIR/yab.deb"
    echo "======================================================="
    echo "SUCCESS: Built package $NEW_VERSION"
    echo "Package copied to: $PROJECT_DIR/yab.deb"
    echo "Original deb file: $DEB_FILE"
    echo "Size: $(du -h "$PROJECT_DIR/yab.deb" | cut -f1)"
    echo "======================================================="
else
    echo "ERROR: Could not find generated .deb package in src-tauri/target/release/bundle/deb/"
    exit 1
fi
