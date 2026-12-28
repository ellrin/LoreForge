#!/bin/sh
# Puts the website together in site/dist. The icons come from the apps, so a new icon needs no copy here.
set -eu
cd "$(dirname "$0")"
rm -rf dist && mkdir -p dist/icons
cp -R index.html style.css data.js main.js preview.png vendor dist/
cp ../docs/assets/readme/research-map.svg dist/map.svg
for a in Brain Reader Course Echo Lab Council Chron Paper Slide Shelf; do
  cp "../L-$a/apps/desktop/icons/logo.svg" "dist/icons/$(echo "$a" | tr 'A-Z' 'a-z').svg"
done
cp ../L-Deck/Resources/logo.svg dist/icons/deck.svg
