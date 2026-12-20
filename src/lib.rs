//! AtlasMap: a minimap HUD for Starling (Sunrise native mod).
//! v0.5.2: hybrid overworld scan — surface-stable generally (v0.5.1
//! fixed column scan from near build height, independent of player Y),
//! but auto-switches to a cave layer around the player when thick rock
//! overhead says the player is underground. Other dimensions keep the
//! player-relative scan. v0.5.0: End-portal marker (incremental
//! underground scan for
//! end_portal / end_portal_frame / end_gateway, persisted per dimension)
//! plus v0.4.2: 64px north-up minimap with real terrain colors (vanilla map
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
/// Surface search window around the player's Y (non-overworld only).
const SCAN_UP: i32 = 32;
const SCAN_DOWN: i32 = 48;
/// Overworld: fixed full-column surface scan, independent of player Y,
/// so the map shows the surface generally and does not change when the
/// player ascends/descends (caves, towers, cliffs). 319 is the top
/// buildable block; -64 the world bottom.
const OVERWORLD_TOP_Y: i32 = 319;
const OVERWORLD_BOTTOM_Y: i32 = -64;
/// Coarse probe step for the overworld column scan: probe every 16
/// blocks down from the top, then refine the 15 blocks above the first
/// colored probe. A naive 319..-64 scan would cost ~256 reads for a
/// typical y=64 surface column; probing costs ~17 + up to 15 refine
/// reads, comparable to the old player-relative window. Trade-off: a
/// colored layer thinner than the probe step with air at both probes
/// around it (e.g. a lone 1-block floating platform) can be skipped in
/// favour of the ground below; trees, roofs and terrain are thick
/// enough to hit a probe or the refine segment above one.
const OVERWORLD_PROBE_STEP: i32 = 16;
const UNKNOWN: u32 = 0xFF2A2E33;
/// Cave detection (overworld only): sample the column above the
/// player's head plus four columns 3 blocks out; a column counts as
/// "underground" when the solid overhead is thick (see cave_column),
/// and cave mode needs a majority (3 of 5) so a cliff wall, house
/// roof or tree canopy next to/above the player does not trigger it.
/// The candidate mode must hold for CAVE_CONFIRM_FRAMES consecutive
/// frames before switching, so standing at a cave mouth does not
/// flicker between surface and cave layers.
const CAVE_SCAN_UP: i32 = 80;
const CAVE_CONFIRM_FRAMES: u32 = 30;
/// Cave layer window: start just above the player's feet level
/// (anchor_y + 1) so tunnel ceilings are not drawn instead of the
/// floor, down to anchor_y - CAVE_SCAN_DOWN for drops/pits. The Y
/// anchor only moves after a >=6-block vertical change, so jumping
/// or small steps do not redraw the layer.
const CAVE_SCAN_DOWN: i32 = 48;
const CAVE_REANCHOR_Y: i32 = 6;
/// End-portal scan: columns sampled every 2 blocks out to this radius
/// (beyond the 64-block map half-width, so the marker can edge-clamp
/// and point the way), full Y column in slices under a read budget.
const PORTAL_RADIUS: i32 = 80;
const PORTAL_STEP: i32 = 2;
const PORTAL_READS_PER_FRAME: usize = 3072;
const PORTAL_BOTTOM_Y: i32 = -64;

#[derive(Clone)]
struct Cache {
    /// ARGB per pixel, row-major; row 0 is north (-Z).
    pixels: [u32; SIDE * SIDE],
    heights: [i32; SIDE * SIDE],
    /// World block coords + dimension + cave flag + Y anchor the cache
    /// is anchored to (map center). In surface mode the scan window is
    /// fixed and Y is ignored, so vertical movement alone never
    /// re-anchors; in cave mode anchor_y fixes the layer drawn.
    anchor: Option<(i32, i32, String, bool, i32)>,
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

#[derive(Clone)]
struct Portal {
    x: i32,
    y: i32,
    z: i32,
    dimension: String,
    kind: String,
}

#[derive(Default)]
struct Portals {
    loaded: bool,
    list: Vec<Portal>,
}

/// Incremental portal scan state: walks sampled columns row by row,
/// resuming mid-column when the per-frame read budget runs out.
#[derive(Default)]
struct PortalScan {
    anchor: Option<(i32, i32, String)>,
    col: usize,
    y: Option<i32>,
    top_y: i32,
    /// Running average of hits in the current cycle (cluster center).
    hits: u32,
    sum: (i64, i64, i64),
    kind: String,
}

/// Surface/cave mode with switch debounce (see CAVE_CONFIRM_FRAMES).
#[derive(Default)]
struct ModeState {
    cave: bool,
    pending: Option<(bool, u32)>,
}

#[derive(Default)]
struct Mod {
    mode: Mutex<ModeState>,
    portals: Mutex<Portals>,
    portal_scan: Mutex<PortalScan>,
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

        // End-portal marker: bigger purple ring-diamond with white
        // outline and an "End" label, edge-clamped like waypoints so it
        // points the way when the portal is outside the box.
        if let Some([px, _, pz]) = pos {
            let dimension = current_dimension(host);
            let portals = self.portals.lock().unwrap();
            for portal in portals.list.iter().filter(|p| p.dimension == dimension) {
                let dx = ((portal.x as f64 - px) / BLOCKS_PER_PIXEL as f64)
                    .clamp(-(BOX as f64 / 2.0 - 5.0), BOX as f64 / 2.0 - 5.0);
                let dz = ((portal.z as f64 - pz) / BLOCKS_PER_PIXEL as f64)
                    .clamp(-(BOX as f64 / 2.0 - 5.0), BOX as f64 / 2.0 - 5.0);
                let (mx, my) = (x + BOX / 2.0 + dx as f32, y + BOX / 2.0 + dz as f32);
                for (dy, w) in [(-5.0f32, 1.0f32), (-4.0, 3.0), (-3.0, 5.0), (-2.0, 7.0), (-1.0, 9.0), (0.0, 9.0), (1.0, 7.0), (2.0, 5.0), (3.0, 3.0), (4.0, 1.0)] {
                    draw.fill([mx - w / 2.0, my + dy, w, 1.0], 0xFFFFFFFF);
                }
                for (dy, w) in [(-4.0f32, 1.0f32), (-3.0, 3.0), (-2.0, 5.0), (-1.0, 7.0), (0.0, 7.0), (1.0, 5.0), (2.0, 3.0), (3.0, 1.0)] {
                    draw.fill([mx - w / 2.0, my + dy, w, 1.0], 0xFF7B1FA2);
                }
                draw.fill([mx - 1.0, my - 1.0, 3.0, 3.0], 0xFF101418);
                draw.fill([mx, my, 1.0, 1.0], 0xFFE1BEE7);
                draw.text("End", [mx + 5.0, my - 4.0], 0xFFE1BEE7, true);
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
            None => vec!["AtlasMap".to_string()],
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
            return "AtlasMap: no player position".to_string();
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
        format!("AtlasMap: أُضيفت {} عند {}, {}, {}", wp.name, wp.x, wp.y, wp.z)
    }

    fn delete_nearest_waypoint(&self, host: &mut dyn ClientHost) -> String {
        self.load_waypoints(host);
        let Some(pos) = host.local_player().and_then(|p| p.entity().position(host)) else {
            return "AtlasMap: no player position".to_string();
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
                format!("AtlasMap: حُذفت {}", wp.name)
            }
            None => "AtlasMap: لا توجد نقاط لحذفها".to_string(),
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


    fn portals_path(host: &dyn ClientHost) -> PathBuf {
        host.instance_dir()
            .join("sunrise-mod-data")
            .join("atlascraft")
            .join("portals.txt")
    }

    fn load_portals(&self, host: &dyn ClientHost) {
        let mut portals = self.portals.lock().unwrap();
        if portals.loaded {
            return;
        }
        portals.loaded = true;
        let Ok(text) = std::fs::read_to_string(Self::portals_path(host)) else {
            return;
        };
        for line in text.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() == 5 {
                if let (Ok(x), Ok(y), Ok(z)) =
                    (parts[1].parse(), parts[2].parse(), parts[3].parse())
                {
                    portals.list.push(Portal {
                        dimension: parts[0].to_string(),
                        x,
                        y,
                        z,
                        kind: parts[4].to_string(),
                    });
                }
            }
        }
    }

    fn save_portals(&self, host: &dyn ClientHost) {
        let path = Self::portals_path(host);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let portals = self.portals.lock().unwrap();
        let text: Vec<String> = portals
            .list
            .iter()
            .map(|p| format!("{}\t{}\t{}\t{}\t{}", p.dimension, p.x, p.y, p.z, p.kind))
            .collect();
        let _ = std::fs::write(&path, text.join("\n"));
    }

    /// Record/refresh the portal for a dimension (one per dimension:
    /// the stronghold portal, the End exit portal/gateway). Persisted
    /// so the marker keeps pointing the way from far away.
    fn record_portal(&self, host: &dyn ClientHost, portal: Portal) {
        self.load_portals(host);
        {
            let mut portals = self.portals.lock().unwrap();
            // Avoid rewriting the file every frame while the scan
            // refines the cluster center by a block at a time.
            if let Some(old) = portals.list.iter().find(|p| p.dimension == portal.dimension) {
                if (old.x - portal.x).abs() <= 1
                    && (old.y - portal.y).abs() <= 1
                    && (old.z - portal.z).abs() <= 1
                    && old.kind == portal.kind
                {
                    return;
                }
            }
            portals.list.retain(|p| p.dimension != portal.dimension);
            portals.list.push(portal);
        }
        self.save_portals(host);
    }

    /// Incremental underground scan for End portal blocks. Detection:
    /// host.block_state_id("minecraft:end_portal") etc. resolve the
    /// default state in BOTH Nightly and Starling 0.9.3 (0.9.3 book:
    /// baked-models / fluid-interactions; Nightly BlockStatesHost), and
    /// state.block() compares the block ignoring properties, so portal
    /// frames match in any facing/eye variant. Columns are sampled
    /// every PORTAL_STEP blocks out to PORTAL_RADIUS, scanning the full
    /// Y column (portal is underground) under a per-frame read budget,
    /// resuming mid-column. A cycle restarts when the player moves
    /// >32 blocks or changes dimension; hits are averaged into a
    /// cluster center and recorded as soon as found.
    fn scan_portal(
        &self,
        host: &dyn ClientHost,
        level: mod_api::LevelRef,
        px: f64,
        py: f64,
        pz: f64,
    ) {
        self.load_portals(host);
        let dimension = current_dimension(host);
        let center = (px.floor() as i32, pz.floor() as i32);
        let keys: Vec<(mod_api::BlockKey, &str)> = [
            ("minecraft:end_portal", "end_portal"),
            ("minecraft:end_portal_frame", "end_portal_frame"),
            ("minecraft:end_gateway", "end_gateway"),
        ]
        .iter()
        .filter_map(|(id, kind)| host.block_state_id(id).map(|st| (st.block(), *kind)))
        .collect();
        if keys.is_empty() {
            return;
        }
        let side = (2 * PORTAL_RADIUS / PORTAL_STEP + 1) as usize;
        let mut found: Option<Portal> = None;
        {
            let mut scan = self.portal_scan.lock().unwrap();
            let restart = match &scan.anchor {
                None => true,
                Some((ax, az, dim)) => {
                    *dim != dimension
                        || (center.0 - ax).abs().max((center.1 - az).abs()) > 32
                }
            };
            if restart {
                scan.anchor = Some((center.0, center.1, dimension.clone()));
                scan.col = 0;
                scan.y = None;
                scan.top_y = (py.floor() as i32 + 48).min(160);
                scan.hits = 0;
                scan.sum = (0, 0, 0);
                scan.kind.clear();
            }
            let (ax, az, _) = scan.anchor.clone().unwrap();
            let mut budget = PORTAL_READS_PER_FRAME;
            while budget > 0 && scan.col < side * side {
                let (row, col) = (scan.col / side, scan.col % side);
                let wx = ax + (col as i32 * PORTAL_STEP - PORTAL_RADIUS);
                let wz = az + (row as i32 * PORTAL_STEP - PORTAL_RADIUS);
                let mut y = scan.y.unwrap_or(scan.top_y);
                let mut column_done = false;
                while budget > 0 && y >= PORTAL_BOTTOM_Y {
                    budget -= 1;
                    match level.block_state(host, [wx, y, wz]) {
                        None => {
                            column_done = true; // unloaded column
                            break;
                        }
                        Some(state) => {
                            if let Some((_, kind)) =
                                keys.iter().find(|(key, _)| *key == state.block())
                            {
                                // Prefer the portal surface over its frame.
                                if scan.hits == 0 || *kind != "end_portal_frame" {
                                    if *kind != "end_portal_frame"
                                        && scan.kind == "end_portal_frame"
                                    {
                                        scan.hits = 0;
                                        scan.sum = (0, 0, 0);
                                    }
                                    scan.kind = kind.to_string();
                                    scan.hits += 1;
                                    scan.sum.0 += wx as i64;
                                    scan.sum.1 += y as i64;
                                    scan.sum.2 += wz as i64;
                                    let n = scan.hits as i64;
                                    found = Some(Portal {
                                        x: (scan.sum.0 / n) as i32,
                                        y: (scan.sum.1 / n) as i32,
                                        z: (scan.sum.2 / n) as i32,
                                        dimension: dimension.clone(),
                                        kind: scan.kind.clone(),
                                    });
                                }
                            }
                        }
                    }
                    y -= 1;
                }
                if column_done || y < PORTAL_BOTTOM_Y {
                    scan.col += 1;
                    scan.y = None;
                } else {
                    scan.y = Some(y);
                }
            }
            if scan.col >= side * side {
                // Cycle finished; next frame starts a fresh one only
                // after moving (anchor kept), by parking col at end
                // until the restart check fires. If nothing was found
                // this cycle, keep any persisted marker.
                if scan.hits == 0 {
                    scan.anchor = None;
                }
            }
        }
        if let Some(portal) = found {
            self.record_portal(host, portal);
        }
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
        self.scan_portal(host, level, px, py, pz);
        let states = host.block_states();
        let center = (px.floor() as i32, pz.floor() as i32);
        // Dimension via the documented-in-both level.dimension().id(host)
        // form (id() is Option<&str> in 0.9.3, Option<String> in Nightly;
        // the map bridges both).
        let dimension = level
            .dimension()
            .id(host)
            .map(|id| id.to_string())
            .unwrap_or_else(|| "minecraft:overworld".to_string());
        let overworld = dimension == "minecraft:overworld";
        // Hybrid overworld: surface-stable generally, cave layer when
        // underground. Detection + debounce only in the overworld;
        // elsewhere the mode resets to surface (player-relative scan).
        let cave = if overworld {
            let candidate = detect_cave(host, level, &states, px, py, pz);
            let mut mode = self.mode.lock().unwrap();
            match candidate {
                Some(c) if c != mode.cave => {
                    let count = match mode.pending {
                        Some((p, n)) if p == c => n + 1,
                        _ => 1,
                    };
                    if count >= CAVE_CONFIRM_FRAMES {
                        mode.cave = c;
                        mode.pending = None;
                    } else {
                        mode.pending = Some((c, count));
                    }
                }
                Some(_) => mode.pending = None,
                None => {} // unloaded overhead: keep current mode
            }
            mode.cave
        } else {
            *self.mode.lock().unwrap() = ModeState::default();
            false
        };
        let player_y = py.floor() as i32;
        // Non-overworld window (Nether roof, End islands) as before;
        // overworld windows are chosen per row from the cache anchor.
        let (top_y, bottom_y) = (player_y + SCAN_UP, player_y - SCAN_DOWN);

        let mut cache = self.cache.lock().unwrap();
        let (dimension_changed, mode_changed) = match &cache.anchor {
            Some((_, _, dim, was_cave, _)) => (*dim != dimension, *was_cave != cave),
            None => (false, false),
        };
        let reanchor = match &cache.anchor {
            None => true,
            Some((ax, az, _, _, anchor_y)) => {
                let moved = (center.0 - ax).abs().max((center.1 - az).abs());
                // Surface mode: XZ movement only, Y never re-anchors.
                // Cave mode: also re-anchor after a real level change.
                let level_changed = cave && (player_y - anchor_y).abs() >= CAVE_REANCHOR_Y;
                dimension_changed
                    || mode_changed
                    || level_changed
                    || moved >= 16
                    || (cache.next_row == 0 && moved >= 4)
            }
        };
        if reanchor {
            cache.anchor = Some((center.0, center.1, dimension, cave, player_y));
            cache.next_row = 0;
            if dimension_changed || mode_changed {
                // Don't show the previous dimension's / layer's terrain
                // while the rows cycle over.
                cache.pixels = [UNKNOWN; SIDE * SIDE];
                cache.heights = [i32::MIN; SIDE * SIDE];
            }
        }
        let (ax, az, _, _, anchor_y) = cache.anchor.clone().unwrap();

        for _ in 0..ROWS_PER_FRAME {
            let row = cache.next_row;
            let wz = az + (row as i32 - SIDE as i32 / 2) * BLOCKS_PER_PIXEL;
            for col in 0..SIDE {
                let wx = ax + (col as i32 - SIDE as i32 / 2) * BLOCKS_PER_PIXEL;
                let (color, height) = if overworld && !cave {
                    column_color_surface(host, level, &states, wx, wz)
                } else if overworld {
                    // Cave layer: floor/walls around the anchored level,
                    // starting below tunnel ceilings (anchor_y + 1).
                    column_color(
                        host,
                        level,
                        &states,
                        wx,
                        wz,
                        anchor_y + 1,
                        anchor_y - CAVE_SCAN_DOWN,
                    )
                } else {
                    column_color(host, level, &states, wx, wz, top_y, bottom_y)
                };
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

/// Overworld surface color for one column: first map-colored block
/// scanning the fixed OVERWORLD_TOP_Y..=OVERWORLD_BOTTOM_Y column,
/// independent of player Y. Probes every OVERWORLD_PROBE_STEP blocks,
/// then refines the segment above the first colored probe so tree
/// canopies and roofs keep their true top block/height. Water/leaves
/// stop the scan exactly as in column_color (they have map colors);
/// air/colorless blocks are skipped. Unloaded column (block_state
/// None at any probe) = UNKNOWN.
fn column_color_surface(
    host: &dyn ClientHost,
    level: mod_api::LevelRef,
    states: &mod_api::BlockStates<'_>,
    wx: i32,
    wz: i32,
) -> (Option<u8>, i32) {
    // Some(id) = colored block, None = air/colorless, Err = unloaded.
    let read = |y: i32| -> Result<Option<u8>, ()> {
        let state = level.block_state(host, [wx, y, wz]).ok_or(())?;
        Ok(states.map_color(state).filter(|id| *id != 0))
    };
    let mut probe = OVERWORLD_TOP_Y;
    loop {
        match read(probe) {
            Err(()) => return (None, i32::MIN), // unloaded column
            Ok(Some(id)) => {
                // Refine above the probe: the true surface may sit in
                // the segment between this probe and the one above.
                let mut y = (probe + OVERWORLD_PROBE_STEP - 1).min(OVERWORLD_TOP_Y);
                while y > probe {
                    match read(y) {
                        Err(()) => return (None, i32::MIN),
                        Ok(Some(top_id)) => return (Some(top_id), y),
                        Ok(None) => y -= 1,
                    }
                }
                return (Some(id), probe);
            }
            Ok(None) => {
                if probe <= OVERWORLD_BOTTOM_Y {
                    return (None, i32::MIN);
                }
                probe = (probe - OVERWORLD_PROBE_STEP).max(OVERWORLD_BOTTOM_Y);
            }
        }
    }
}

/// One sampled column counts as underground when the solid overhead
/// is thick: a continuous run of >=8 map-colored blocks starting
/// within 48 blocks above the head (cave roof under terrain; a house
/// roof / tree canopy / bridge is 1-3 thick), or >=12 solid blocks in
/// total with the topmost >=24 above the player and the first within
/// 16 (layered caves/basements with air gaps between floors).
fn cave_column(max_run: i32, total: i32, first_dist: Option<i32>, top_dist: i32) -> bool {
    match first_dist {
        None => false,
        Some(first) => {
            (max_run >= 8 && first <= 48) || (total >= 12 && top_dist >= 24 && first <= 16)
        }
    }
}

/// Underground? Samples the column above the player's head and four
/// columns 3 blocks out (so a vertical shaft or cave mouth overhead
/// does not hide the cave, and one cliff/building wall beside the
/// player is not enough): cave when at least 3 of 5 columns have
/// thick solid overhead. "Solid" = nonzero vanilla map color, the
/// same proxy the terrain scan uses (air/torch/glass are colorless).
/// None when too many sampled columns are unloaded to judge.
fn detect_cave(
    host: &dyn ClientHost,
    level: mod_api::LevelRef,
    states: &mod_api::BlockStates<'_>,
    px: f64,
    py: f64,
    pz: f64,
) -> Option<bool> {
    let (cx, cz) = (px.floor() as i32, pz.floor() as i32);
    let start_y = py.floor() as i32 + 2; // above the head
    let top_y = (start_y + CAVE_SCAN_UP).min(OVERWORLD_TOP_Y);
    let mut cave_cols = 0;
    let mut judged = 0;
    for (dx, dz) in [(0, 0), (3, 0), (-3, 0), (0, 3), (0, -3)] {
        let (mut run, mut max_run, mut total) = (0, 0, 0);
        let mut first_dist = None;
        let mut top_dist = 0;
        let mut unloaded = false;
        for y in start_y..=top_y {
            let Some(state) = level.block_state(host, [cx + dx, y, cz + dz]) else {
                unloaded = true;
                break;
            };
            if states.map_color(state).filter(|id| *id != 0).is_some() {
                run += 1;
                max_run = max_run.max(run);
                total += 1;
                if first_dist.is_none() {
                    first_dist = Some(y - start_y);
                }
                top_dist = y - start_y;
            } else {
                run = 0;
            }
        }
        if unloaded && total == 0 {
            continue; // cannot judge this column
        }
        judged += 1;
        if cave_column(max_run, total, first_dist, top_dist) {
            cave_cols += 1;
        }
    }
    if judged < 3 {
        None
    } else {
        Some(cave_cols >= 3)
    }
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
    format!("AtlasMap says hello, {player}!")
}

#[cfg(test)]
mod tests {
    #[test]
    fn greets_the_player_by_name() {
        assert_eq!(super::greeting("Alex"), "AtlasMap says hello, Alex!");
    }

    #[test]
    fn cave_column_thresholds() {
        // Open sky / house roof / tree canopy: thin overhead, surface.
        assert!(!super::cave_column(0, 0, None, 0));
        assert!(!super::cave_column(1, 1, Some(1), 1));
        assert!(!super::cave_column(3, 4, Some(2), 6));
        // Cave roof: thick continuous rock overhead.
        assert!(super::cave_column(30, 30, Some(3), 33));
        // Layered basement/cave: gaps, but lots of solid far above.
        assert!(super::cave_column(4, 14, Some(2), 28));
        // Thick but very far overhead (deep ravine under an overhang
        // lip / floating island): not a cave layer.
        assert!(!super::cave_column(10, 10, Some(60), 70));
    }
}
