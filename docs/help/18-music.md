## Samples and music files

Recorded sounds (`.wav`) and tracker music (`.pt3`).

### `sample_play(s)`, `sample_loop(s)`

Plays a recorded sound in the background: once, or over and over.

```lua
asset boom = "assets/boom.wav"
sample_play(boom)
while sample_playing() do vsync() end
print("bang")                   --> bang
```

* A `.wav` file with 8 or 16 bits, not compressed, mono or stereo (it becomes mono).
* One sample sounds at a time; a new one replaces it. The AY channels sound beside it.
* While it sounds the DMA is busy, so clearing the picture and drawing pictures is slower.
* A second at 15.6 kHz takes about 15 KB.

See also: `sample_stop`, `asset`, `beep`

### `sample_stop()`, `sample_playing() -> bool`

Stops the sample, and tells whether one is sounding.

```lua
asset hum = "assets/hum.wav"
sample_loop(hum)
pause(50)
sample_stop()
print(sample_playing())         --> false
```

See also: `sample_play`

### `music_play(m)`, `music_once(m)`

Plays a `.pt3` module (ProTracker 3 or Vortex Tracker II): over and over, or once.

```lua
asset tune = "assets/tune.pt3"
music_play(tune)
pause(100)
music_stop()
print(music_playing())          --> false
```

* A second parameter chooses the AY chip, 0 to 2 (0 when left out): `music_play(tune, 1)`. Keep the effects on the channels of the other chips.
* The compiler works the module out in advance, so it takes almost no time while the game runs.

See also: `music_stop`, `play`, `asset`

### `music_stop()`, `music_playing() -> bool`

Stops the music, and tells whether it is sounding.

```lua
asset tune = "assets/tune.pt3"
music_once(tune)
print(music_playing())          --> true
music_stop()
```

See also: `music_play`
