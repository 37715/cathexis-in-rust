Cathexis

A minimalist, lightweight 3D lightcycle-inspired game built with Rust and Bevy. Modern, white aesthetic with smooth performance on modest hardware.

Controls
- Left Arrow or Z: Turn 90° left
- Right Arrow or X: Turn 90° right

Mechanics
- Trail walls are left behind as you ride.
- Health lets you head-on collide briefly; regenerates over time.
- Grinding: tap a wall, then ride alongside with no health loss; proximity builds speed up to +50%.
- Speed falls back to default when away from walls.
- Health damage scales with penetration depth × speed.

Build
1. Install Rust: https://rustup.rs
2. Run (release build recommended):
   cargo run --release

Assets
- Download Inter variable font: https://rsms.me/inter/
- Place at: assets/fonts/Inter-VariableFont_slnt,wght.ttf

Notes
- White background with black/greyscale minimalist UI and bike.
- Designed to be very lightweight; release build recommended.

