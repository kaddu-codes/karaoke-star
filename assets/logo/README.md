# Logo

- `design/icon/karaoke-star-icon.svg` (and its VectorCraft source) is the app icon.
- `mark.svg` is the same without the purple square, for the start screen.
- The `.rgba` files are those two at 256 by 256 pixels, 8-bit RGBA with straight alpha, built into the program. Make them again after changing the SVGs:

```
magick -background none -density 2400 assets/logo/mark.svg -resize 256x256 -gravity center -extent 256x256 -depth 8 rgba:assets/logo/mark-256.rgba
magick -background none -density 2400 design/icon/karaoke-star-icon.svg -resize 256x256 -depth 8 rgba:assets/logo/icon-256.rgba
```
