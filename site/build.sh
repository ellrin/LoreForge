#!/bin/sh
# Puts the website together in site/dist. The icons come from the apps, so a new icon needs no copy here.
set -eu
cd "$(dirname "$0")"
rm -rf dist && mkdir -p dist/icons
cp -R index.html style.css data.js main.js preview.png vendor dist/
for a in Brain Reader Course Echo Lab Council Chron Paper Slide Shelf Control; do
  cp "../L-$a/apps/desktop/icons/logo.svg" "dist/icons/$(echo "$a" | tr 'A-Z' 'a-z').svg"
done
cp ../L-Deck/Resources/logo.svg dist/icons/deck.svg
# the pictures of the apps are the ones the READMEs show
mkdir dist/shots && cp ../docs/assets/apps/*.jpg dist/shots/
