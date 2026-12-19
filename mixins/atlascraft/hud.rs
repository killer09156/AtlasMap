// AtlasCraft phase 1: coordinates box, top-left.
fn atlascraft_hud(
    game: &mut crate::game::Game<'_>,
    batch: &mut horizon_client::hud::HudBatch,
    corners: &mut horizon_client::extras_hud::Corners,
) {
    let _ = corners;
    if !game.native_playing() {
        return;
    }
    let player = match game.native_player() {
        Some(p) => p,
        None => return,
    };
    let text = format!("X {:.0}  Y {:.0}  Z {:.0}", player.x, player.y, player.z);
    let width = game.native_text_width(&text);
    game.native_fill(
        batch,
        [4 as _, 4 as _, (width + 8) as _, 14 as _],
        0x99000000u32 as _,
    );
    game.native_text(batch, &text, [8 as _, 7 as _], 0xFFFFFFu32 as _, true);
}
