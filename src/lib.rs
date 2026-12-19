//! AtlasCraft: a minimap HUD for Starling (Sunrise native mod).
//! v0.4.2: 64px north-up minimap with real terrain colors (vanilla map
//! colors), directional player arrow, north indicator, live X/Y/Z
//! coordinates, and persistent waypoints managed with the P/O keys
//! (drawn [+]/[-] buttons). No client commands: CommandEvent does not
//! exist in Starling 0.9.3, and entity markers are paused because
//! LevelRef::entities_in (Nightly) vs visit_entities_in (0.9.3) have no
//! common form. Coverage is ~128 blocks across the box
//! (2 blocks per pixel). Terrain is scanned incrementally (a few rows per
//! frame) into a cache so no frame pays for a full rescan on the tablet.
use std::path::PathBuf;
use std::sync::Mutex;

use mod_api::{
    self, ClientHost, ClientTickPostEvent, Hooks, HostBlockStates, KeyRegistration,
    PlayerLoggedInEvent, Registrar, RegistrationContext, RenderGuiPostEvent, ServerHost, Text,
};

/// Map box edge in GUI pixels.
const BOX: f32 = 64.0;
const MARGIN: f32 = 6.0;
/// Pixels per side; each pixel samples one world column 2 blocks apart.
const SIDE: usize = 64;
const BLOCKS_PER_PIXEL: i32 = 2;
/// Rows rescanned per frame; a full refresh takes SIDE/ROWS_PER_FRAME frames.
const ROWS_PER_FRAME: usize = 2;
/// Surface search window around the player's Y.
const SCAN_UP: i32 = 32;
const SCAN_DOWN: i32 = 48;
const UNKNOWN: u32 = 0xFF2A2E33;

#[derive(Clone)]
struct Cache {
    /// ARGB per pixel, row-major; row 0 is north (-Z).
    pixels: [u32; SIDE * SIDE],
    heights: [i32; SIDE * SIDE],
    /// World block coords the cache is anchored to (map center).
    anchor: Option<(i32, i32)>,
    next_row: usize,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            pixels: [UNKNOWN; SIDE * SIDE],
            heights: [i32::MIN; SIDE * SIDE],
            anchor: None,
            next_row: 0,
        }
    }
}

#[derive(Clone)]
struct Waypoint {
    name: String,
    x: i32,
    y: i32,
    z: i32,
    dimension: String,
}

#[derive(Default)]
struct Waypoints {
    loaded: bool,
    list: Vec<Waypoint>,
}

#[derive(Default)]
struct Mod {
    cache: Mutex<Cache>,
    waypoints: Mutex<Waypoints>,
    /// Previous physical key states for edge detection in client_tick_post.
    keys: Mutex<(bool, bool)>,
}

#[mod_api::sunrise_mod]
impl Hooks for Mod {
    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        if let Some(player) = host.player(event.player) {
            let _ = player.tell(host, Text::literal(greeting(event.name)));
        }
    }

    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        // Listed in Options > Controls and on the mod's settings page in
        // both Nightly and Starling 0.9.3. The press itself is polled via
        // host.is_key_down (documented in both); the raw mod-id read
        // (host.consume_click) is Nightly-only and 0.9.3's
        // host.mod_key_mapping handle does not exist in Nightly, so neither
        // is used. A GoyControl custom touch button bound to P/O, a
        // controller button mapped to P/O, or a keyboard all drive this.
        r.register_key_mapping(KeyRegistration::new("add_waypoint", "key.keyboard.p"));
        r.register_key_mapping(KeyRegistration::new("delete_waypoint", "key.keyboard.o"));
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        if !host.playing() {
            *self.keys.lock().unwrap() = (false, false);
            return;
        }
        let add_down = host.is_key_down("key.keyboard.p");
        let del_down = host.is_key_down("key.keyboard.o");
        let (prev_add, prev_del) = {
            let mut keys = self.keys.lock().unwrap();
            let prev = *keys;
            *keys = (add_down, del_down);
            prev
        };
        if add_down && !prev_add {
            let reply = self.add_auto_waypoint(host);
            let _ = host.chat_line(Text::literal(reply));
        } else if del_down && !prev_del {
            let reply = self.delete_nearest_waypoint(host);
            let _ = host.chat_line(Text::literal(reply));
        }
    }

    // Drawn in render_gui_post, not a registered GUI layer: GuiLayer /
    // GuiLayerDrawEvent exist in the current Sunrise Nightly SDK but not in
    // Starling 0.9.3's build, while render_gui_post + DrawContext exist in
    // both. Terrain reads (level.block_state, host.block_states().map_color
    // / map_color_rgba / is_air, entity.level) are likewise documented in
    // both the Nightly SDK and Starling 0.9.3's modding book.
    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        let player = host.local_player();
        let pos = player.and_then(|p| p.entity().position(host));

        if let (Some(player), Some([px, py, pz])) = (player, pos) {
            self.refresh(host, player, px, py, pz);
        }
        self.load_waypoints(host);

        let draw = &mut *event.draw;
        let (x, y) = (MARGIN, MARGIN);

        // Terrain pixels, run-length merged per row to cut fill calls.
        {
            let cache = self.cache.lock().unwrap();
            for row in 0..SIDE {
                let mut col = 0;
                while col < SIDE {
                    let color = cache.pixels[row * SIDE + col];
                    let start = col;
                    while col < SIDE && cache.pixels[row * SIDE + col] == color {
                        col += 1;
                    }
                    draw.fill(
                        [x + start as f32, y + row as f32, (col - start) as f32, 1.0],
                        color,
                    );
                }
            }
        }

        // Border.
        draw.fill([x, y, BOX, 1.0], 0xFF8A939E);
        draw.fill([x, y + BOX - 1.0, BOX, 1.0], 0xFF8A939E);
        draw.fill([x, y, 1.0, BOX], 0xFF8A939E);
        draw.fill([x + BOX - 1.0, y, 1.0, BOX], 0xFF8A939E);

        // North indicator, top center (map is north-up).
        let n_w = draw.text_width("N");
        let nx = x + (BOX - n_w) / 2.0;
        draw.fill([nx - 2.0, y + 1.0, n_w + 4.0, 10.0], 0xB0101418);
        draw.text("N", [nx, y + 2.0], 0xFFFF5555, true);

        // Waypoints, then the player arrow.
        if let Some([px, _, pz]) = pos {
            let dimension = current_dimension(host);
            let waypoints = self.waypoints.lock().unwrap();
            for wp in &waypoints.list {
                if wp.dimension != dimension {
                    continue;
                }
                // Clamp to the map edge when outside coverage; the diamond
                // sitting on the border shows the direction to head.
                let dx = ((wp.x as f64 - px) / BLOCKS_PER_PIXEL as f64)
                    .clamp(-(BOX as f64 / 2.0 - 3.0), BOX as f64 / 2.0 - 3.0);
                let dz = ((wp.z as f64 - pz) / BLOCKS_PER_PIXEL as f64)
                    .clamp(-(BOX as f64 / 2.0 - 3.0), BOX as f64 / 2.0 - 3.0);
                let (wx, wy) = (x + BOX / 2.0 + dx as f32, y + BOX / 2.0 + dz as f32);
                // Diamond: white outline rows, magenta fill.
                for (dy, w) in [(-3.0f32, 1.0f32), (-2.0, 3.0), (-1.0, 5.0), (0.0, 5.0), (1.0, 3.0), (2.0, 1.0)] {
                    draw.fill([wx - w / 2.0, wy + dy, w, 1.0], 0xFFFFFFFF);
                }
                for (dy, w) in [(-2.0f32, 1.0f32), (-1.0, 3.0), (0.0, 3.0), (1.0, 1.0)] {
                    draw.fill([wx - w / 2.0, wy + dy, w, 1.0], 0xFFFF55FF);
                }
                if let Some(first) = wp.name.chars().next() {
                    let letter = first.to_string();
                    draw.text(&letter, [wx + 3.0, wy - 4.0], 0xFFFFAAFF, true);
                }
            }
        }

        // Player arrow at the center, pointing where the player faces.
        // Yaw 0 = south (+Z, down on the north-up map), 90 = west, etc.
        let (cx, cy) = (x + BOX / 2.0, y + BOX / 2.0);
        let yaw = player
            .and_then(|p| p.entity().rotation(host))
            .map(|[yaw, _]| yaw)
            .unwrap_or(180.0);
        draw_arrow(draw, cx, cy, yaw);

        // Coordinates strip under the box. Drawn as separate segments at
        // computed x offsets: a single string gets bidi-reordered by the
        // Arabic text shaping on the tablet ("521- ,64 ,110-").
        let segments: Vec<String> = match pos {
            Some([px, py, pz]) => vec![
                format!("X {}", px.floor() as i64),
                format!("Y {}", py.floor() as i64),
                format!("Z {}", pz.floor() as i64),
            ],
            None => vec!["AtlasCraft".to_string()],
        };
        let gap = 4.0;
        let widths: Vec<f32> = segments.iter().map(|s| draw.text_width(s)).collect();
        let total: f32 = widths.iter().sum::<f32>() + gap * (segments.len() - 1) as f32;
        let strip_w = (total + 6.0).max(BOX);
        draw.fill([x, y + BOX + 2.0, strip_w, 12.0], 0xB0101418);
        let mut sx = x + ((strip_w - total) / 2.0).max(2.0);
        for (segment, w) in segments.iter().zip(&widths) {
            draw.text(segment, [sx, y + BOX + 4.0], 0xFFFFFFFF, true);
            sx += w + gap;
        }

        // Waypoint buttons under the strip: [+] adds (key P), [-] deletes
        // nearest (key O). Drawn indicators that flash while the key is
        // held; on the tablet a GoyControl custom touch button bound to
        // P/O placed over them is the tap target (no in-world touch-click
        // hook exists in both SDKs).
        let by = y + BOX + 16.0;
        for (i, (label, key, color)) in [
            ("+", "key.keyboard.p", 0xFF2E7D32u32),
            ("-", "key.keyboard.o", 0xFF8E2F2Fu32),
        ]
        .iter()
        .enumerate()
        {
            let bx = x + i as f32 * 20.0;
            let held = host.is_key_down(key);
            draw.fill([bx, by, 18.0, 14.0], if held { 0xFFFFFFFF } else { *color });
            draw.fill([bx, by, 18.0, 1.0], 0xFF8A939E);
            draw.fill([bx, by + 13.0, 18.0, 1.0], 0xFF8A939E);
            draw.fill([bx, by, 1.0, 14.0], 0xFF8A939E);
            draw.fill([bx + 17.0, by, 1.0, 14.0], 0xFF8A939E);
            let lw = draw.text_width(label);
            draw.text(
                label,
                [bx + (18.0 - lw) / 2.0, by + 3.0],
                if held { 0xFF101418 } else { 0xFFFFFFFF },
                true,
            );
        }
    }
}

impl Mod {
    fn add_auto_waypoint(&self, host: &mut dyn ClientHost) -> String {
        self.load_waypoints(host);
        let Some(pos) = host.local_player().and_then(|p| p.entity().position(host)) else {
            return "AtlasCraft: no player position".to_string();
        };
        let wp = {
            let mut waypoints = self.waypoints.lock().unwrap();
            let mut n = 1;
            while waypoints.list.iter().any(|w| w.name == format!("نقطة {n}")) {
                n += 1;
            }
            let wp = Waypoint {
                name: format!("نقطة {n}"),
                x: pos[0].floor() as i32,
                y: pos[1].floor() as i32,
                z: pos[2].floor() as i32,
                dimension: current_dimension(host),
            };
            waypoints.list.push(wp.clone());
            wp
        };
        self.save_waypoints(host);
        format!("AtlasCraft: أُضيفت {} عند {}, {}, {}", wp.name, wp.x, wp.y, wp.z)
    }

    fn delete_nearest_waypoint(&self, host: &mut dyn ClientHost) -> String {
        self.load_waypoints(host);
        let Some(pos) = host.local_player().and_then(|p| p.entity().position(host)) else {
            return "AtlasCraft: no player position".to_string();
        };
        let dimension = current_dimension(host);
        let removed = {
            let mut waypoints = self.waypoints.lock().unwrap();
            let nearest = waypoints
                .list
                .iter()
                .enumerate()
                .filter(|(_, w)| w.dimension == dimension)
                .min_by_key(|(_, w)| {
                    let dx = w.x as i64 - pos[0].floor() as i64;
                    let dz = w.z as i64 - pos[2].floor() as i64;
                    dx * dx + dz * dz
                })
                .map(|(i, _)| i);
            nearest.map(|i| waypoints.list.remove(i))
        };
        match removed {
            Some(wp) => {
                self.save_waypoints(host);
                format!("AtlasCraft: حُذفت {}", wp.name)
            }
            None => "AtlasCraft: لا توجد نقاط لحذفها".to_string(),
        }
    }

    fn waypoints_path(host: &dyn ClientHost) -> PathBuf {
        host.instance_dir()
            .join("sunrise-mod-data")
            .join("atlascraft")
            .join("waypoints.txt")
    }

    fn load_waypoints(&self, host: &dyn ClientHost) {
        let mut waypoints = self.waypoints.lock().unwrap();
        if waypoints.loaded {
            return;
        }
        waypoints.loaded = true;
        let Ok(text) = std::fs::read_to_string(Self::waypoints_path(host)) else {
            return;
        };
        for line in text.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() == 5 {
                if let (Ok(x), Ok(y), Ok(z)) = (
                    parts[1].parse(),
                    parts[2].parse(),
                    parts[3].parse(),
                ) {
                    waypoints.list.push(Waypoint {
                        name: parts[0].to_string(),
                        x,
                        y,
                        z,
                        dimension: parts[4].to_string(),
                    });
                }
            }
        }
    }

    fn save_waypoints(&self, host: &dyn ClientHost) {
        let path = Self::waypoints_path(host);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let waypoints = self.waypoints.lock().unwrap();
        let text: Vec<String> = waypoints
            .list
            .iter()
            .map(|w| format!("{}\t{}\t{}\t{}\t{}", w.name, w.x, w.y, w.z, w.dimension))
            .collect();
        let _ = std::fs::write(&path, text.join("\n"));
    }

    /// Rescan a few rows of the cached map around the player.
    fn refresh(
        &self,
        host: &dyn ClientHost,
        player: mod_api::PlayerRef,
        px: f64,
        py: f64,
        pz: f64,
    ) {
        let Some(level) = player.level(host) else {
            return;
        };
        let states = host.block_states();
        let center = (px.floor() as i32, pz.floor() as i32);
        let top_y = py.floor() as i32 + SCAN_UP;
        let bottom_y = py.floor() as i32 - SCAN_DOWN;

        let mut cache = self.cache.lock().unwrap();
        let reanchor = match cache.anchor {
            None => true,
            Some((ax, az)) => {
                let moved = (center.0 - ax).abs().max((center.1 - az).abs());
                moved >= 16 || (cache.next_row == 0 && moved >= 4)
            }
        };
        if reanchor {
            cache.anchor = Some(center);
            cache.next_row = 0;
        }
        let (ax, az) = cache.anchor.unwrap();

        for _ in 0..ROWS_PER_FRAME {
            let row = cache.next_row;
            let wz = az + (row as i32 - SIDE as i32 / 2) * BLOCKS_PER_PIXEL;
            for col in 0..SIDE {
                let wx = ax + (col as i32 - SIDE as i32 / 2) * BLOCKS_PER_PIXEL;
                let (color, height) = column_color(host, level, &states, wx, wz, top_y, bottom_y);
                let idx = row * SIDE + col;
                let north_h = if row > 0 {
                    cache.heights[(row - 1) * SIDE + col]
                } else {
                    height
                };
                cache.pixels[idx] = shade(color, height, north_h, &states);
                cache.heights[idx] = height;
            }
            cache.next_row = (row + 1) % SIDE;
        }
    }
}

/// Directional player arrow: white-outlined orange triangle approximated
/// with 1px fills, rotated in 16 steps. Minecraft yaw: 0=south(+Z, map
/// down), 90=west(-X, map left), 180=north(-Z, map up), 270=east.
fn draw_arrow(draw: &mut dyn mod_api::DrawContext, cx: f32, cy: f32, yaw: f32) {
    // Direction the arrow points on the north-up map.
    let rad = (yaw + 90.0).to_radians();
    let (dx, dy) = (rad.cos(), rad.sin());
    // Triangle: tip ahead, two back corners perpendicular.
    let tip = (cx + dx * 5.0, cy + dy * 5.0);
    let back = (cx - dx * 3.5, cy - dy * 3.5);
    let (px, py) = (-dy, dx);
    let left = (back.0 + px * 3.5, back.1 + py * 3.5);
    let right = (back.0 - px * 3.5, back.1 - py * 3.5);
    // Rasterize by scanline over the bounding box (9x9 at most).
    for row in -5..=5 {
        for col in -5..=5 {
            let (fx, fy) = (cx + col as f32, cy + row as f32);
            if point_in_triangle(fx, fy, tip, left, right) {
                let edge = !point_in_triangle(fx + 1.0, fy, tip, left, right)
                    || !point_in_triangle(fx - 1.0, fy, tip, left, right)
                    || !point_in_triangle(fx, fy + 1.0, tip, left, right)
                    || !point_in_triangle(fx, fy - 1.0, tip, left, right);
                let color = if edge { 0xFFFFFFFF } else { 0xFFFF8800 };
                draw.fill([fx, fy, 1.0, 1.0], color);
            }
        }
    }
}

fn point_in_triangle(
    x: f32,
    y: f32,
    a: (f32, f32),
    b: (f32, f32),
    c: (f32, f32),
) -> bool {
    let sign = |p: (f32, f32), q: (f32, f32), r: (f32, f32)| {
        (p.0 - r.0) * (q.1 - r.1) - (q.0 - r.0) * (p.1 - r.1)
    };
    let d1 = sign((x, y), a, b);
    let d2 = sign((x, y), b, c);
    let d3 = sign((x, y), c, a);
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

/// Packed map-color id (unshaded palette id) + surface height for one
/// world column; UNKNOWN height i32::MIN when unloaded / nothing found.
fn column_color(
    host: &dyn ClientHost,
    level: mod_api::LevelRef,
    states: &mod_api::BlockStates<'_>,
    wx: i32,
    wz: i32,
    top_y: i32,
    bottom_y: i32,
) -> (Option<u8>, i32) {
    let mut y = top_y;
    while y >= bottom_y {
        let Some(state) = level.block_state(host, [wx, y, wz]) else {
            return (None, i32::MIN); // unloaded column
        };
        // Air and other colorless blocks (torch, glass, ...) have map
        // color 0: keep looking down. (No is_air check: that fact exists
        // in Starling 0.9.3's docs but not in the Nightly SDK.)
        if let Some(id) = states.map_color(state) {
            if id != 0 {
                return (Some(id), y);
            }
        }
        y -= 1;
    }
    (None, i32::MIN)
}

fn shade(
    id: Option<u8>,
    height: i32,
    north_height: i32,
    states: &mod_api::BlockStates<'_>,
) -> u32 {
    let Some(id) = id else { return UNKNOWN };
    let shade = if height > north_height {
        2
    } else if height < north_height {
        0
    } else {
        1
    };
    match states.map_color_rgba(id.saturating_mul(4).saturating_add(shade)) {
        Some([r, g, b, a]) if a != 0 => {
            ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32
        }
        _ => UNKNOWN,
    }
}

/// Current dimension id via the documented-in-both form
/// level.dimension().id(host); host.dimension() is Nightly-only evidence.
fn current_dimension(host: &dyn ClientHost) -> String {
    host.local_player()
        .and_then(|p| p.level(host))
        .and_then(|level| level.dimension().id(host).map(|id| id.to_string()))
        .unwrap_or_else(|| "minecraft:overworld".to_string())
}

fn greeting(player: &str) -> String {
    format!("atlascraft says hello, {player}!")
}

#[cfg(test)]
mod tests {
    #[test]
    fn greets_the_player_by_name() {
        assert_eq!(super::greeting("Alex"), "atlascraft says hello, Alex!");
    }
}
