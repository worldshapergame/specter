# Lunar maps

Source: [NASA Scientific Visualization Studio, CGI Moon Kit](https://science.nasa.gov/svs/cgi-moon-kit/), NASA/GSFC, Arizona State University and MIT. The LRO Wide Angle Camera mosaic supplies actual maria, highlands and ray systems. The Lunar Orbiter Laser Altimeter grid supplies slopes. Neither map is procedural.

* [LROC colour mosaic](https://assets.science.nasa.gov/content/dam/science/cds/svs/a000000/a004700/a004720/lroc_color_2k.jpg) converted to 2048 x 1024 single-channel sRGB luminance in lroc_2k.r8. The input SHA-256 is f7130a1822681fa7512d7dcfd40db8c10b9ba4f06777910348698260ed7a2170.
* [LOLA elevations](https://assets.science.nasa.gov/content/dam/science/cds/svs/a000000/a004700/a004720/ldem_4_uint.tif) converted to little-endian 1440 x 720 unsigned half-metre samples in lola_4.r16. Heights have a constant offset that cancels in the gradient. The input SHA-256 is e6668bec27fc9b8fbb02d198c7ddfb08eedeeb790167b494f95e6b34201da05e.

The zero meridian runs down the centre. North is at the top. The following format conversions preserve the original grids.

```sh
ffmpeg -i lroc_color_2k.jpg -pix_fmt gray -frames:v 1 -f rawvideo lroc_2k.r8
ffmpeg -i ldem_4_uint.tif -pix_fmt gray16le -frames:v 1 -f rawvideo lola_4.r16
```

These files are embedded at compile time. No downloads or extra files are needed on the player's machine.
