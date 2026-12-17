# Profile pictures

The built-in animals are from Microsoft's Fluent Emoji,
https://github.com/microsoft/fluentui-emoji, in their Flat style, under the
MIT licence (`LICENSE` here). Each SVG was turned into a 256 by 256 PNG with
the animal 190 pixels wide in the middle and a clear background:

    inkscape "<animal>_flat.svg" --export-type=png --export-width=190 --export-filename=tmp.png
    magick tmp.png -background none -gravity center -extent 256x256 -strip <file>.png

`src/avatars.rs` builds them into the program and puts each on its own
background colour. The order there is the profiles' picture numbers: add new
animals at the end only.

| File | Fluent Emoji |
|---|---|
| `cat.png` | Cat face |
| `bear.png` | Bear |
| `rabbit.png` | Rabbit face |
| `chicken.png` | Chicken |
| `fox.png` | Fox |
| `panda.png` | Panda |
| `koala.png` | Koala |
| `frog.png` | Frog |
| `shrimp.png` | Shrimp |
| `fish.png` | Fish |
| `octopus.png` | Octopus |
| `dog.png` | Dog face |
| `penguin.png` | Penguin |
| `owl.png` | Owl |
| `crab.png` | Crab |
| `turtle.png` | Turtle |
| `hamster.png` | Hamster |
| `unicorn.png` | Unicorn |
