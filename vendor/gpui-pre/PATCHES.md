# Patches to gpui-pre 0.3.16 and gpui-pre-macos 0.3.16

These are `gpui-pre` and `gpui-pre-macos` 0.3.16 from crates.io (Zed's `gpui` and `gpui_macos`, the gpui-pre snapshot
of zed@344bcda), vendored with the changes below. Each change is marked `PATCH` in the source. The vendored copies
leave out upstream's `docs/`, `examples/`, `benches/`, `tests/` and `test_fonts/`, and the manifest's `[[example]]` and
`[[test]]` targets. Only the desktop app (`apps/doze-app`) links them. The root `Cargo.toml` points `[patch.crates-io]`
here (and at `vendor/gpui-pre-macos`). `vendor/gpui-pre-apple` carries the same manifest change (its PATCHES.md §5).

gpui-pre-macos has the manifest change (§1), the answer to a Mac that powers off (§6) and a still window's memory (§7).

## History

- 0.3.12 (zed@d2a4fb6), vendored 2026-11-15.
- 0.3.16 (zed@344bcda), 2026-12-11, with gpui-component 0.13.0, which pins it. §5 was added the same day, in its own change. §1 applied again unchanged: upstream's
  `decode_gif_image` and `decode_webp_image` are the same code as in 0.3.12, and still the only users of the dropped
  codecs.

## 1. The image crate with PNG only (`Cargo.toml` in all three crates, `src/platform.rs`)

Upstream depends on `image` with every format it can decode: bmp, dds, exr, ff, gif, hdr, ico, jpeg, png, pnm, qoi,
tga, tiff and webp, plus rayon. The list is hard-coded in the `[dependencies.image]` of gpui-pre, gpui-pre-macos and
gpui-pre-apple, not behind a feature, and cargo features only add, so the app cannot turn any of them off. The patch
sets `features = ["png"]` in all three.

What the app decodes:
- the two tray icons (`apps/doze-app/assets/tray/*.png`), which AppKit decodes (`NSImage`, doze-os `ui`), not `image`;
- SVG everywhere else: the icons and the brand mark. SVG goes through resvg and usvg, not through `image`.

Nothing in the app loads a JPEG, GIF, WebP, TIFF or any other raster format.

Code changes: `decode_gif_image` and `decode_webp_image` (`src/platform.rs`) used `image::codecs::{gif, webp}`, which
are not compiled without those features. They now return an error ("not built into this gpui"), so the image cache
shows the same failure it shows for any undecodable image. `decode_animated_frames` is kept for an upgrade to compare
against, with `#[allow(dead_code)]`. The unused `Rgba` import is gone.

**Measured** (darwin/arm64, `release-app`, 2026-11-15): 15,257,328 B to **14,526,560 B (−730,768 B)**, 650 to 634
package lines in CI's count. The crates that leave the app: exr, tiff, qoi, half, lebe, fax, bit_field, zune-inflate and
zerocopy-derive. gif, image-webp and zune-jpeg stay, because resvg uses them for images embedded in an SVG.

**Checked** (2026-11-15): I rendered `doze-app shot --fixture larder` with this build and with the build before the patch, in dark
and light, for library, tiles, map, palette, about and instance. The icons (home, bell, copy, the density lines) and
the bat mark (`brand/doze.svg`, through `img()`: `guess_format` refuses it and it goes to the SVG renderer) draw the
same in both builds. About is byte-identical. The other screens differ only in text the fixture's clock moves and in app-finish's
last commit, which the comparison build predates.

**Upgrading gpui-pre**: re-apply the manifest change to the three crates, and check that `decode_gif_image` and
`decode_webp_image` are still the only users of the dropped codecs (`rg 'image::codecs'`).

## 2. `std::mem::DropGuard` (dropped)

0.3.16's `GpuiBorrow` holds its lease in `std::mem::DropGuard`, and gpui-pre-macros 0.3.16 strips doc comments with
`str::trim_prefix`. Neither was stable on Rust 1.99.1, so the first cut of this upgrade carried a private `DropGuard`
in `src/app.rs` and vendored gpui-pre-macros only to replace `trim_prefix` with `strip_prefix`. The workspace's
toolchain moved to Rust 1.100.1 (#317), where both are stable, so both shims are dropped: `src/app.rs` is upstream's
again, and gpui-pre-macros comes from crates.io unchanged (no `vendor/gpui-pre-macros`, no `[patch.crates-io]` line).
The number is kept so §3 and later keep theirs.

## 3. A built path, scaled and moved (`src/path_builder.rs`: `Path::scaled_and_moved`, since 0.3.16)

0.3.16 draws paths differently (zed #66809: closed contours of monotone quadratic curves binned into tiles, no
tessellated triangles and no intermediate texture), and its `Path` keeps its curves private. 0.3.12's `Path<Pixels>`
had public vertices and bounds. The app's Map builds each line and arrowhead once per zoom level and draws it at
every zoom near that level, scaled and offset (`apps/doze-app/src/map/cache.rs`, `place`), so it needs to move a
built path. The patch adds `Path::scaled_and_moved(scale, offset)`: each curve's ends are scaled and moved, its
quadratic terms (`a` and `b`, differences of points) only scaled; a positive scale keeps every curve monotone and
its winding sign. No other code changes.

**Upgrading**: keep it while `Path` has no public transform; if upstream adds one, use that and drop this.

## 4. Lints

None changed: `vendor/` is outside the workspace.

## 5. SVG text is opt-in (`Cargo.toml`, `src/svg_renderer.rs`, since 0.3.16)

Upstream builds resvg with `text`, `system-fonts` and `memmap-fonts`, so every SVG can draw `<text>` with a system or
bundled font. That brings a font database, a shaper and a font reader (in 0.49: fontdb, harfrust, skrifa, read-fonts,
and ttf-parser for upstream's emoji fallback), hard-coded in `[dependencies.resvg]`, which a dependant cannot turn off.

What the app draws as SVG: its icons and the bat mark (`apps/doze-app/assets`, and the inline icons in
`apps/doze-app/src/assets.rs`); none has a `<text>` element (`rg "<text" apps/doze-app` finds only a doc comment in
`driver.rs`). gpui-component 0.13's charts measure labels with GPUI's own text system
(`gpui_base::plot::label::measure_text_width`), not with the SVG renderer.

The patch adds a feature, `svg-text`, off by default, that turns on resvg's three text features and `ttf-parser`. With
it off:
- `SvgRenderer::new` builds usvg's default options, with no font resolver: an SVG's `<text>` parses and draws nothing;
- `SvgRenderer::measure_text_width` keeps its signature and returns `Ok(0.0)`; nothing the app links calls it;
- upstream's font code (the font database, the fallback cache, the emoji fallback, the bundled and generic fonts) is
  unchanged behind `#[cfg(feature = "svg-text")]`; upstream's `new` is `usvg_options` under that feature, word for
  word. The in-file tests, which read fonts the vendored copy leaves out, compile only with it.

With `svg-text` on, the code is upstream's: `cargo check -p doze-app --features gpui/svg-text` builds without a warning.

**Measured**: the app is 1,026,800 bytes smaller (5 %) and links 13 packages fewer; its first frame and its idle
memory are the same.

**Upgrading gpui-pre**: re-apply the manifest change and the attributes (`rg "svg-text" src/svg_renderer.rs` lists
them), and check that the app's SVGs still have no text and that gpui-component still measures labels with GPUI's text
system.

## 6. A Mac that powers off waits for the app (gpui-pre-macos `src/power_off.rs`, `src/platform.rs`; gpui-pre `src/platform.rs`, `src/app.rs`, 2026-12-28)

Upstream's app delegate has no `applicationShouldTerminate:`, so an app that is asked to quit by a shutdown, a restart or a
logout is gone at once, and has no way to finish something first. The patch adds:
- `App::on_power_off(callback)` and `App::let_power_off()`, over two `Platform` methods that do nothing by default, so the
  other platforms are unchanged;
- on macOS, `applicationShouldTerminate:`: a quit event with a reason (`why?`) other than "quit all", or one without a reason
  within 60 s of `NSWorkspaceWillPowerOffNotification`, is answered `NSTerminateLater`, and the callback is told. Any other
  quit, and any quit while nobody listens, is answered `NSTerminateNow`, which is what AppKit does without the method;
- the answer that follows is always yes: when the app says so, 43 s after the question at the latest, or 3 s after it when
  the main queue is not served and the app could not be told. The two limits are run loop timers for that reason;
- each quit has a number, which its timers and its answer carry: somebody may stop a logout, and what is left of that one
  must not answer the next.

**Checked** (2026-12-28, Darwin 27, debug build): the app sent itself the event with `shut`, `rlgo` (as an attribute and as a
parameter), none after the notice, `quia`, none, and from a block of the main queue. A real shutdown was not tried.

**Upgrading gpui-pre**: `rg "PATCH.*(§6|power_off)"` finds the places; drop it if upstream answers
`applicationShouldTerminate:` itself.

## 7. A still or hidden window gives its drawables back (gpui-pre-macos `src/window.rs`, 2027-01-02)

Upstream's Metal layer keeps every drawable it has handed out, up to three, for as long as the window lives, seen or not.
Each is the whole window's pixels: 16 MB at 1280 × 800 on a 2× display. The patch sets the layer's drawable size to one
pixel, which lets the spare ones go; the last frame stays on the layer, so nothing changes on the screen. `draw` puts the
size back before the next frame, whatever asked for it. It happens:
- when nothing has been drawn for two seconds (`release_drawables_once_still`: one timer at a time, none while nothing is
  drawn);
- when AppKit says the window is hidden (`window_did_change_occlusion_state`).

**Measured** (2027-01-02, `release-app`, `doze-app bench --fixture market --on-top`, 1280 × 800 on a 2× display, three
alternating runs each, the middle one): the window open and idle 71 MB before, 55 MB after, with 1 drawable where there
were 2. With `--churn`, once it had been maximised and resized, still or hidden alike: 73 to 76 MB before (three runs),
57 to 60 MB after (three runs). A window hidden before it has drawn twice holds one drawable either way (54 MB). The last one
stays: it is what the layer shows. Idle frames and the first frame are the same; the program is 16 bytes larger. The
first draw after a pause takes 0.3 to 1.4 ms (0.1 to 0.3 without the patch), one that also resizes 4 to 7 ms with it or
without.

**Checked**: each frame of the window recorded while it was still for 15 s and drew again, was maximised, resized, put
over the whole screen without leaving its Space, minimised, hidden and brought back: none was blank, and none was stretched that
was not without the patch. Not tried: native full screen, a move to a 1× display, another Space.

**Open**: in one run the display went to sleep while the window was being resized, and it kept 2 drawables (73 MB) for as
long as the display was off. Why is not known, nor how the window looks when the display comes back.

**Upgrading gpui-pre**: `rg "PATCH.*§7" src/window.rs` finds the places. Drop it when upstream gives drawables back itself,
or when `just app-bench --fixture market --churn` counts no more of them without it.

## 8. A press ends the wait for a tooltip (`src/elements/div.rs`, 2027-01-02)

Upstream's `clear_active_tooltip_if_not_hoverable` takes a tooltip on show away when a button is pressed, and lets one that
still waits its half second come up, over the menu or the dialog that the press opened. The patch ends the wait too. Its
other caller, a scroll, already ends it. No figures: it is about how it feels.

**Checked**: `a_press_ends_the_wait_for_a_tip` in `apps/doze-app/src/widgets.rs` fails without it.

**Upgrading gpui-pre**: drop it when that test passes without it.
