use bevy::app::PluginGroupBuilder;
use bevy::input::common_conditions::input_just_pressed;
use bevy::input_focus::{AutoFocus, InputFocus};
use bevy::math::I8Vec2;
use bevy::math::ops::exp;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
#[cfg(not(target_arch = "wasm32"))]
use bevy::settings::SaveSettingsSync;
use bevy::settings::{ReflectSettingsGroup, SaveSettingsDeferred, SettingsGroup, SettingsPlugin};
use bevy::sprite_render::AlphaMode2d;
use bevy::text::{EditableText, FontSize, TextCursorStyle};
use bevy::ui::Pressed;
use bevy::ui_widgets::{Activate, ActivateOnPress, Button, TextInput};
use bevy::window::{CursorOptions, PrimaryWindow};
#[cfg(not(target_arch = "wasm32"))]
use bevy::window::{ExitCondition, WindowCloseRequested};
use bevy_rand::plugin::EntropyPlugin;
use bevy_rand::prelude::{GlobalRng, WyRand};

use rand::prelude::IteratorRandom;
use std::collections::HashMap;
use std::time::Duration;
use strum::IntoEnumIterator;
use strum_macros::EnumIter;

// ============================
// Model: authoritative data
// ============================

type MaybeTetromino = Option<Tetromino>;
type Board = [[MaybeTetromino; BOARD_WIDTH]; BOARD_HEIGHT];

const START_LINE_DROP_DURATION: f32 = 1.0;
const BOARD_WIDTH: usize = 10;
const BOARD_HEIGHT: usize = 28;
const VISIBLE_ROWS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Piece {
    tetromino: Tetromino,
    origin: I8Vec2,
    rotation: Rotation,
}

// CCW rotation
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Rotation {
    #[default]
    R0,
    R90,
    R180,
    R270,
}

#[derive(Resource, Debug)]
struct Game {
    board: Board,
    active_piece: Option<Piece>,
    next_tetromino: Tetromino,
    score: u64,
    level: u64,
}

const SCOREBOARD_LIMIT: usize = 10;
const MAX_SCORE_NAME_CHARS: usize = 16;

#[derive(Debug, Clone, Reflect, PartialEq, Eq)]
struct ScoreEntry {
    name: String,
    score: u64,
}

#[derive(Resource, SettingsGroup, Reflect, Default)]
#[reflect(Resource, SettingsGroup, Default)]
#[settings_group(group = "scoreboard")]
struct ScoreboardSettings {
    entries: Vec<ScoreEntry>,
}

#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ScoreAttempt {
    #[default]
    AwaitingName,
    Saved,
}

#[derive(Component)]
struct ScoreNameInput;

fn normalize_score_name(name: &str) -> String {
    let name: String = name
        .chars()
        .filter(|character| !character.is_control())
        .take(MAX_SCORE_NAME_CHARS)
        .collect();
    let name = name.trim();
    if name.is_empty() {
        "PLAYER".to_owned()
    } else {
        name.to_owned()
    }
}

fn insert_score(entries: &mut Vec<ScoreEntry>, name: &str, score: u64) -> bool {
    let entry = ScoreEntry {
        name: normalize_score_name(name),
        score,
    };
    let index = entries
        .iter()
        .position(|existing| score > existing.score)
        .unwrap_or(entries.len());
    if index >= SCOREBOARD_LIMIT {
        return false;
    }
    entries.insert(index, entry);
    entries.truncate(SCOREBOARD_LIMIT);
    true
}

/// Whether `score` would earn a slot on the current scoreboard. Mirrors
/// `insert_score`: any score qualifies while there is room, otherwise it must
/// beat the lowest ranked entry.
fn qualifies_for_scoreboard(entries: &[ScoreEntry], score: u64) -> bool {
    score != 0
        && (entries.len() < SCOREBOARD_LIMIT
            || entries.last().is_some_and(|lowest| score > lowest.score))
}

fn format_scoreboard(entries: &[ScoreEntry]) -> String {
    let mut lines = vec!["HIGH SCORES".to_owned()];
    if entries.is_empty() {
        lines.push("No scores yet".to_owned());
    } else {
        lines.extend(entries.iter().enumerate().map(|(index, entry)| {
            format!("{:>2}. {:<16} {:>8}", index + 1, entry.name, entry.score)
        }));
    }
    lines.join("\n")
}

impl Default for Game {
    fn default() -> Game {
        Game {
            board: [[None; BOARD_WIDTH]; BOARD_HEIGHT],
            active_piece: None,
            next_tetromino: Tetromino::default(),
            score: 0,
            level: 1,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, EnumIter)]
enum Tetromino {
    #[default]
    O,
    I,
    L,
    J,
    S,
    Z,
    T,
}

type TetrominoShape = [I8Vec2; 3];

// (0, 0) is implicit rotation center of each shape
const fn shape(t: Tetromino) -> TetrominoShape {
    match t {
        Tetromino::O => [I8Vec2::new(1, 0), I8Vec2::new(0, 1), I8Vec2::new(1, 1)],
        Tetromino::I => [I8Vec2::new(-1, 0), I8Vec2::new(1, 0), I8Vec2::new(2, 0)],
        Tetromino::L => [I8Vec2::new(0, 1), I8Vec2::new(-1, 0), I8Vec2::new(-2, 0)],
        Tetromino::J => [I8Vec2::new(0, 1), I8Vec2::new(1, 0), I8Vec2::new(2, 0)],
        Tetromino::S => [I8Vec2::new(-1, 0), I8Vec2::new(0, 1), I8Vec2::new(1, 1)],
        Tetromino::Z => [I8Vec2::new(1, 0), I8Vec2::new(0, 1), I8Vec2::new(-1, 1)],
        Tetromino::T => [I8Vec2::new(-1, 0), I8Vec2::new(1, 0), I8Vec2::new(0, 1)],
    }
}

const SPAWN_ORIGIN: I8Vec2 = I8Vec2::new(3, 19);

// ============================
// Model: pure rule functions
// ============================

fn rotate_ccw(r: Rotation) -> Rotation {
    match r {
        Rotation::R0 => Rotation::R90,
        Rotation::R90 => Rotation::R180,
        Rotation::R180 => Rotation::R270,
        Rotation::R270 => Rotation::R0,
    }
}

fn rotate_cw(r: Rotation) -> Rotation {
    match r {
        Rotation::R0 => Rotation::R270,
        Rotation::R270 => Rotation::R180,
        Rotation::R180 => Rotation::R90,
        Rotation::R90 => Rotation::R0,
    }
}

fn occupied_cells(piece: &Piece) -> [I8Vec2; 4] {
    let shape = shape(piece.tetromino);
    let spawn: [I8Vec2; 4] = [(0, 0).into(), shape[0], shape[1], shape[2]];
    let rotation_vec: I8Vec2 = match piece.rotation {
        Rotation::R0 => (1, 0).into(),
        Rotation::R90 => (0, 1).into(),
        Rotation::R180 => (-1, 0).into(),
        Rotation::R270 => (0, -1).into(),
    };
    spawn.map(|c| piece.origin + rotation_vec.rotate(c))
}

fn can_place(board: &Board, piece: &Piece) -> bool {
    occupied_cells(piece).iter().all(|c| {
        c.x >= 0
            && c.x < BOARD_WIDTH as i8
            && c.y >= 0
            && c.y < BOARD_HEIGHT as i8
            && board[c.y as usize][c.x as usize].is_none()
    })
}

fn write_piece(board: &mut Board, piece: &Piece) {
    for c in occupied_cells(piece) {
        board[c.y as usize][c.x as usize] = Some(piece.tetromino);
    }
}

/// Result of moving a piece down one row: it either moved to a lower cell or
/// came to rest on the stack. `Landed` carries the piece to lock.
enum StepDown {
    Moved(Piece),
    Landed(Piece),
}

fn step_down(board: &Board, piece: Piece) -> StepDown {
    let candidate = Piece {
        origin: piece.origin - I8Vec2::new(0, 1),
        ..piece
    };
    if can_place(board, &candidate) {
        StepDown::Moved(candidate)
    } else {
        StepDown::Landed(piece)
    }
}

/// Remove completed rows. Returns count.
fn compact_rows(board: &mut Board) -> usize {
    let mut write_row = 0usize;
    let mut cleared = 0usize;
    for read_row in 0..BOARD_HEIGHT {
        if board[read_row].iter().all(Option::is_some) {
            cleared += 1;
        } else {
            if write_row != read_row {
                board[write_row] = board[read_row];
            }
            write_row += 1;
        }
    }
    for row in board[write_row..].iter_mut() {
        *row = [None; BOARD_WIDTH];
    }
    cleared
}

fn speed_seconds_per_row(level: u64) -> f64 {
    exp(-((level - 1) as f32) / 5.).into()
}

// ============================
// Presentation resources
// ============================

const BLOCK_SIZE: f32 = 50.;
const PLAYFIELD_SIZE: Vec2 = Vec2::new(10. * BLOCK_SIZE, 20. * BLOCK_SIZE);
const PREVIEW_SIZE: Vec2 = Vec2::new(4. * BLOCK_SIZE, 4. * BLOCK_SIZE);
const PREVIEW_ANCHOR: Vec2 = Vec2::new(PLAYFIELD_SIZE.x / 2. + 5. * BLOCK_SIZE, 5. * BLOCK_SIZE);
const PREVIEW_FRAME_SIZE: Vec2 = Vec2::new(PREVIEW_SIZE.x * 1.1, PREVIEW_SIZE.y * 1.1);

/// Bounding box of all playfield and preview content around the playfield
/// center, used to fit the view to the window.
const CONTENT_WIDTH: f32 = 2. * (PREVIEW_ANCHOR.x + PREVIEW_SIZE.x / 2.);
const CONTENT_HEIGHT: f32 = PLAYFIELD_SIZE.y;
const CONTENT_SIZE: Vec2 = Vec2::new(CONTENT_WIDTH, CONTENT_HEIGHT);
const CONTENT_CENTER: Vec2 = Vec2::ZERO;

const COLOR_RED: Color = Color::srgba_u32(0xFF0000FF);
const COLOR_GREEN: Color = Color::srgba_u32(0x00DD00FF);
const COLOR_BLUE: Color = Color::srgba_u32(0x0000FFFF);
const COLOR_YELLOW: Color = Color::srgba_u32(0xFFF500FF);
const COLOR_ORANGE: Color = Color::srgba_u32(0xFF8800FF);
const COLOR_PURPLE: Color = Color::srgba_u32(0xAA00DDFF);
const COLOR_CYAN: Color = Color::srgba_u32(0x00DDDDFF);
const COLOR_WHITE: Color = Color::srgba_u32(0xFFFFFFFF);
const COLOR_BLACK: Color = Color::srgba_u32(0x000000FF);

const PIECE_COLORS: [Color; 7] = [
    COLOR_YELLOW, // O
    COLOR_CYAN,   // I
    COLOR_ORANGE, // L
    COLOR_BLUE,   // J
    COLOR_GREEN,  // S
    COLOR_RED,    // Z
    COLOR_PURPLE, // T
];

#[derive(Resource)]
struct Palette {
    materials: [Handle<ColorMaterial>; 7],
}

fn piece_material(palette: &Palette, kind: Tetromino) -> &Handle<ColorMaterial> {
    &palette.materials[kind as usize]
}

fn board_to_world(cell: I8Vec2) -> Vec2 {
    Vec2::new(
        (cell.x as f32 * BLOCK_SIZE - PLAYFIELD_SIZE.x / 2.) + BLOCK_SIZE / 2.,
        (cell.y as f32 * BLOCK_SIZE - PLAYFIELD_SIZE.y / 2.) + BLOCK_SIZE / 2.,
    )
}

fn preview_to_world(cell: I8Vec2) -> Vec2 {
    Vec2::new(
        PREVIEW_ANCHOR.x - PREVIEW_SIZE.x / 2. + cell.x as f32 * BLOCK_SIZE + BLOCK_SIZE / 2.,
        PREVIEW_ANCHOR.y - PREVIEW_SIZE.y / 2. + cell.y as f32 * BLOCK_SIZE + BLOCK_SIZE / 2.,
    )
}

/// Uniform scale needed to fit all content into a window, preserving its aspect
/// ratio. Content keeps its native size in windows large enough to fit it and
/// only shrinks when necessary.
fn content_scale_for_window(window_size: Vec2) -> f32 {
    (window_size.x / CONTENT_SIZE.x)
        .min(window_size.y / CONTENT_SIZE.y)
        .min(1.0)
}

/// Scale the world and the UI uniformly so all content fits any window size.
fn fit_content_to_window(
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&mut Projection, &mut Transform), With<Camera2d>>,
    mut ui_scale: ResMut<UiScale>,
) {
    let window_size = window.size();
    if window_size.x <= 0. || window_size.y <= 0. {
        return;
    }
    let scale = content_scale_for_window(window_size);

    let (mut projection, mut transform) = camera.into_inner();
    if let Projection::Orthographic(orthographic) = &mut *projection
        && orthographic.scale != 1.0 / scale
    {
        orthographic.scale = 1.0 / scale;
    }
    if transform.translation.truncate() != CONTENT_CENTER {
        transform.translation.x = CONTENT_CENTER.x;
        transform.translation.y = CONTENT_CENTER.y;
    }
    if (ui_scale.0 - scale).abs() > f32::EPSILON {
        ui_scale.0 = scale;
    }
}

fn hide_cursor(mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>) {
    cursor.visible = false;
}

fn show_cursor(mut cursor: Single<&mut CursorOptions, With<PrimaryWindow>>) {
    cursor.visible = true;
}

// ============================
// View components
// ============================

#[derive(Component)]
struct BoardCellView {
    cell: I8Vec2,
    state: MaybeTetromino,
}

#[derive(Component)]
struct ActiveBlockView {
    index: usize,
}

#[derive(Component)]
struct PreviewBlockView {
    index: usize,
}

#[derive(Component)]
struct Frame;

// Pause Menu
#[derive(Component)]
struct PauseMenu;

#[derive(Component, Clone, Copy)]
enum MenuButtonAction {
    Start,
    Continue,
    Restart,
    Exit,
}

#[derive(Component)]
struct MenuItem {
    index: usize,
}

#[derive(Resource, Default)]
struct MenuSelection {
    index: usize,
}

#[derive(Component)]
enum HudValue {
    Score,
    Level,
}

// ============================
// Action queue (data-driven input)
// ============================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BasicAction {
    Left,
    Right,
    SoftDrop,
    HardDrop,
    RotateCcw,
    RotateCw,
}

#[derive(Resource, Default)]
struct ActionQueue(Vec<BasicAction>);

/// Movement keys auto-repeat while held; rotation and hard drop fire once per press.
const REPEATABLE_KEYS: &[(KeyCode, BasicAction)] = &[
    (KeyCode::KeyA, BasicAction::Left),
    (KeyCode::KeyD, BasicAction::Right),
    (KeyCode::KeyS, BasicAction::SoftDrop),
];
const SINGLE_PRESS_KEYS: &[(KeyCode, BasicAction)] = &[
    (KeyCode::KeyQ, BasicAction::RotateCcw),
    (KeyCode::KeyE, BasicAction::RotateCw),
    (KeyCode::Space, BasicAction::HardDrop),
];

/// Seconds per repeat for a held movement key: an initial delay, then
/// progressively faster steps, capped at the final (maximum) speed.
const REPEAT_INTERVALS: &[f32] = &[0.25, 0.16, 0.10, 0.06, 0.04];

#[derive(Default)]
struct RepeatState {
    step: usize,
    elapsed: f32,
}

/// Tracks auto-repeat timing for each held movement key.
#[derive(Resource, Default)]
struct KeyRepeat {
    held: HashMap<KeyCode, RepeatState>,
}

impl KeyRepeat {
    fn press(&mut self, key: KeyCode) {
        self.held.insert(key, RepeatState::default());
    }

    fn release(&mut self, key: KeyCode) {
        self.held.remove(&key);
    }

    /// Advance a held key's timer; returns true when a repeat fires. The interval
    /// shortens with each repeat until it reaches the maximum speed.
    fn tick(&mut self, key: KeyCode, delta: f32) -> bool {
        let Some(state) = self.held.get_mut(&key) else {
            return false;
        };
        state.elapsed += delta;
        let interval = REPEAT_INTERVALS[state.step];
        if state.elapsed < interval {
            return false;
        }
        state.elapsed -= interval;
        state.step = (state.step + 1).min(REPEAT_INTERVALS.len() - 1);
        true
    }
}

// Timer determining fall speed
#[derive(Resource)]
struct GravityTimer(Timer);

// ============================
// Setup: spawn persistent views once
// ============================

fn spawn_hud_row(commands: &mut Commands, label: &str, top: u64, value: HudValue) {
    commands
        .spawn((
            Text::new(label),
            TextShadow::default(),
            Node {
                position_type: PositionType::Absolute,
                top: px(top),
                left: px(50),
                ..default()
            },
            Visibility::Visible,
        ))
        .with_child((
            TextSpan::default(),
            TextFont {
                font_size: FontSize::Px(32.),
                ..default()
            },
            TextColor(COLOR_YELLOW),
            value,
        ));
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    commands.spawn((
        Camera2d,
        Transform::from_xyz(CONTENT_CENTER.x, CONTENT_CENTER.y, 0.0),
    ));

    let block_mesh = meshes.add(Rectangle::new(BLOCK_SIZE - 2., BLOCK_SIZE - 2.));
    let palette = Palette {
        materials: PIECE_COLORS.map(|c| materials.add(c)),
    };

    // HUD
    spawn_hud_row(&mut commands, "SCORE: ", 5, HudValue::Score);
    spawn_hud_row(
        &mut commands,
        "LEVEL: ",
        5 + BLOCK_SIZE as u64,
        HudValue::Level,
    );

    // Play field frame, static
    let playfield_mesh = meshes.add(Rectangle::new(PLAYFIELD_SIZE.x, PLAYFIELD_SIZE.y));
    let playfield_mesh_bg = meshes.add(Rectangle::new(PLAYFIELD_SIZE.x * 1.03, PLAYFIELD_SIZE.y));
    commands.spawn((
        Frame,
        Mesh2d(playfield_mesh_bg),
        MeshMaterial2d(materials.add(ColorMaterial {
            color: COLOR_WHITE,
            alpha_mode: AlphaMode2d::Blend,
            ..default()
        })),
        Transform::from_xyz(0.0, 0.0, -0.2),
    ));
    commands.spawn((
        Frame,
        Mesh2d(playfield_mesh),
        MeshMaterial2d(materials.add(ColorMaterial {
            color: COLOR_BLACK,
            alpha_mode: AlphaMode2d::Blend,
            ..default()
        })),
        Transform::from_xyz(0.0, 0.0, -0.1),
    ));

    // Preview frame and text, static
    commands.spawn((
        Text::new("NEXT"),
        TextShadow::default(),
        TextLayout::justify(Justify::Center),
        TextFont {
            font_size: FontSize::Px(72.0),
            ..default()
        },
        Node {
            position_type: PositionType::Absolute,
            left: Val::Percent(50.),
            bottom: Val::Percent(50.),
            width: px(PREVIEW_FRAME_SIZE.x),
            margin: UiRect {
                left: px(PREVIEW_ANCHOR.x - PREVIEW_FRAME_SIZE.x / 2.),
                bottom: px(PREVIEW_ANCHOR.y + PREVIEW_FRAME_SIZE.y / 2. + 10.),
                ..default()
            },
            ..default()
        },
    ));
    let preview_mesh = meshes.add(Rectangle::new(PREVIEW_SIZE.x, PREVIEW_SIZE.y));
    let preview_mesh_bg = meshes.add(Rectangle::new(PREVIEW_FRAME_SIZE.x, PREVIEW_FRAME_SIZE.y));
    commands.spawn((
        Frame,
        Mesh2d(preview_mesh_bg),
        MeshMaterial2d(materials.add(COLOR_BLACK)),
        Transform::from_xyz(PREVIEW_ANCHOR.x, PREVIEW_ANCHOR.y, -0.2),
    ));
    commands.spawn((
        Frame,
        Mesh2d(preview_mesh),
        MeshMaterial2d(materials.add(COLOR_WHITE)),
        Transform::from_xyz(PREVIEW_ANCHOR.x, PREVIEW_ANCHOR.y, -0.1),
    ));

    // 20x10 persistent board cell views (visible rows only)
    for y in 0..VISIBLE_ROWS as i8 {
        for x in 0..BOARD_WIDTH as i8 {
            let cell = I8Vec2::new(x, y);
            commands.spawn((
                BoardCellView { cell, state: None },
                Mesh2d(block_mesh.clone()),
                MeshMaterial2d(palette.materials[0].clone()),
                Transform::from_translation(board_to_world(cell).extend(0.0)),
                Visibility::Hidden,
            ));
        }
    }

    // 4 persistent active-piece block views
    for index in 0..4 {
        commands.spawn((
            ActiveBlockView { index },
            Mesh2d(block_mesh.clone()),
            MeshMaterial2d(palette.materials[0].clone()),
            Transform::from_xyz(0.0, 0.0, 1.0),
            Visibility::Hidden,
        ));
    }

    // 4 persistent preview block views
    for index in 0..4 {
        commands.spawn((
            PreviewBlockView { index },
            Mesh2d(block_mesh.clone()),
            MeshMaterial2d(palette.materials[0].clone()),
            Transform::from_xyz(0.0, 0.0, 1.0),
            Visibility::Hidden,
        ));
    }

    commands.insert_resource(palette);
}

// ============================
// Input collection
// ============================

fn collect_actions(
    input: Res<ButtonInput<KeyCode>>,
    time: Res<Time<Virtual>>,
    mut queue: ResMut<ActionQueue>,
    mut repeat: ResMut<KeyRepeat>,
) {
    queue.0.clear();
    for &(key, action) in SINGLE_PRESS_KEYS {
        if input.just_pressed(key) {
            queue.0.push(action);
        }
    }
    let delta = time.delta_secs();
    for &(key, action) in REPEATABLE_KEYS {
        if input.just_pressed(key) {
            queue.0.push(action);
            repeat.press(key);
        } else if input.pressed(key) {
            if repeat.tick(key, delta) {
                queue.0.push(action);
            }
        } else {
            repeat.release(key);
        }
    }
}

// ============================
// Simulation: only model mutation
// ============================

fn spawn_first_piece(
    mut game: ResMut<Game>,
    mut rng: Single<&mut WyRand, With<GlobalRng>>,
    mut next_state: ResMut<NextState<AppState>>,
) {
    let current_tetromino = Tetromino::iter().choose(&mut **rng).expect("ENUM FAIL");
    game.next_tetromino = Tetromino::iter().choose(&mut **rng).expect("ENUM FAIL");
    let candidate = Piece {
        tetromino: current_tetromino,
        origin: SPAWN_ORIGIN,
        rotation: Rotation::R0,
    };
    if can_place(&game.board, &candidate) {
        game.active_piece = Some(candidate);
    } else {
        game.active_piece = None;
        next_state.set(AppState::GameOver);
    }
}

fn lock_and_spawn(
    game: &mut Game,
    timer: &mut GravityTimer,
    rng: &mut WyRand,
    piece: Piece,
) -> bool /* spawned_ok */
{
    write_piece(&mut game.board, &piece);
    let cleared = compact_rows(&mut game.board);
    game.score += cleared as u64 * 100;

    let new_level = 1 + game.score / 1000;
    if new_level > game.level {
        game.level = new_level;
        timer
            .0
            .set_duration(std::time::Duration::from_secs_f64(speed_seconds_per_row(
                game.level,
            )));
    }
    timer.0.reset();

    let candidate = Piece {
        tetromino: game.next_tetromino,
        origin: SPAWN_ORIGIN,
        rotation: Rotation::R0,
    };
    game.next_tetromino = Tetromino::iter().choose(rng).expect("ENUM FAIL");
    if can_place(&game.board, &candidate) {
        game.active_piece = Some(candidate);
        true
    } else {
        game.active_piece = None;
        false
    }
}

/// Lock a landed piece and end the turn, transitioning to game over if the
/// next piece cannot spawn. This is the single place where landing is resolved.
fn lock_piece(
    game: &mut Game,
    timer: &mut GravityTimer,
    rng: &mut WyRand,
    next_state: &mut NextState<AppState>,
    piece: Piece,
) {
    if !lock_and_spawn(game, timer, rng, piece) {
        next_state.set(AppState::GameOver);
    }
}

fn simulate(
    mut game: ResMut<Game>,
    mut queue: ResMut<ActionQueue>,
    mut gravity_timer: ResMut<GravityTimer>,
    time: Res<Time<Virtual>>,
    mut rng: Single<&mut WyRand, With<GlobalRng>>,
    mut next_state: ResMut<NextState<AppState>>,
) {
    let mut locked = false;

    for action in queue.0.drain(..) {
        let Some(piece) = game.active_piece else {
            break;
        };

        // Each action either repositions the active piece or yields a landed
        // piece that must be locked. Downward movement shares `step_down`.
        let landed = match action {
            BasicAction::Left => {
                let candidate = Piece {
                    origin: piece.origin - I8Vec2::new(1, 0),
                    ..piece
                };
                if can_place(&game.board, &candidate) {
                    game.active_piece = Some(candidate);
                }
                None
            }
            BasicAction::Right => {
                let candidate = Piece {
                    origin: piece.origin + I8Vec2::new(1, 0),
                    ..piece
                };
                if can_place(&game.board, &candidate) {
                    game.active_piece = Some(candidate);
                }
                None
            }
            // TODO: Wallkicks
            BasicAction::RotateCcw => {
                let candidate = Piece {
                    rotation: rotate_ccw(piece.rotation),
                    ..piece
                };
                if can_place(&game.board, &candidate) {
                    game.active_piece = Some(candidate);
                }
                None
            }
            // TODO: Wallkicks
            BasicAction::RotateCw => {
                let candidate = Piece {
                    rotation: rotate_cw(piece.rotation),
                    ..piece
                };
                if can_place(&game.board, &candidate) {
                    game.active_piece = Some(candidate);
                }
                None
            }
            BasicAction::SoftDrop => {
                let step = step_down(&game.board, piece);
                match step {
                    StepDown::Moved(next) => {
                        game.active_piece = Some(next);
                        None
                    }
                    StepDown::Landed(rest) => Some(rest),
                }
            }
            BasicAction::HardDrop => {
                let mut rest = piece;
                while let StepDown::Moved(next) = step_down(&game.board, rest) {
                    rest = next;
                }
                Some(rest)
            }
        };

        if let Some(rest) = landed {
            lock_piece(
                &mut game,
                &mut gravity_timer,
                &mut rng,
                &mut next_state,
                rest,
            );
            locked = true;
            break;
        }
    }

    if locked {
        return;
    }

    // Gravity
    if !gravity_timer.0.tick(time.delta()).just_finished() {
        return;
    }
    let Some(piece) = game.active_piece else {
        return;
    };
    let step = step_down(&game.board, piece);
    match step {
        StepDown::Moved(next) => game.active_piece = Some(next),
        StepDown::Landed(rest) => {
            lock_piece(
                &mut game,
                &mut gravity_timer,
                &mut rng,
                &mut next_state,
                rest,
            );
        }
    }
}

// ============================
// View sync: project model into Bevy
// ============================

fn sync_board_views(
    game: Res<Game>,
    palette: Res<Palette>,
    mut query: Query<(
        &mut BoardCellView,
        &mut Visibility,
        &mut MeshMaterial2d<ColorMaterial>,
    )>,
) {
    if !game.is_changed() {
        return;
    }
    for (mut view, mut visibility, mut material) in &mut query {
        let cell = view.cell;
        let new_state = game.board[cell.y as usize][cell.x as usize];
        if view.state == new_state {
            continue;
        }
        view.state = new_state;
        match new_state {
            Some(kind) => {
                *visibility = Visibility::Visible;
                material.0 = piece_material(&palette, kind).clone();
            }
            None => {
                *visibility = Visibility::Hidden;
            }
        }
    }
}

fn sync_active_views(
    game: Res<Game>,
    palette: Res<Palette>,
    mut query: Query<(
        &ActiveBlockView,
        &mut Transform,
        &mut Visibility,
        &mut MeshMaterial2d<ColorMaterial>,
    )>,
) {
    if !game.is_changed() {
        return;
    }
    let cells: Option<([I8Vec2; 4], Tetromino)> = game
        .active_piece
        .as_ref()
        .map(|p| (occupied_cells(p), p.tetromino));
    for (view, mut transform, mut visibility, mut material) in &mut query {
        let Some((cells, kind)) = cells else {
            *visibility = Visibility::Hidden;
            continue;
        };
        let cell = cells[view.index];
        // Hide blocks above visible playfield
        if cell.y >= VISIBLE_ROWS as i8 {
            *visibility = Visibility::Hidden;
            continue;
        }
        *visibility = Visibility::Visible;
        material.0 = piece_material(&palette, kind).clone();
        transform.translation = board_to_world(cell).extend(1.0);
    }
}

fn preview_cells(tetromino: Tetromino) -> [I8Vec2; 4] {
    // Use R0 rotation
    let shape = shape(tetromino);
    let spawn: [I8Vec2; 4] = [(0, 0).into(), shape[0], shape[1], shape[2]];
    let offset = I8Vec2::new(-spawn.iter().map(|c| c[0]).fold(0, |min, x| min.min(x)), 1);
    spawn.map(|c| c + offset)
}

fn sync_preview_views(
    game: Res<Game>,
    palette: Res<Palette>,
    mut query: Query<(
        &PreviewBlockView,
        &mut Transform,
        &mut Visibility,
        &mut MeshMaterial2d<ColorMaterial>,
    )>,
) {
    if !game.is_changed() {
        return;
    }
    let cells = preview_cells(game.next_tetromino);
    for (view, mut transform, mut visibility, mut material) in &mut query {
        *visibility = Visibility::Visible;
        material.0 = piece_material(&palette, game.next_tetromino).clone();
        transform.translation = preview_to_world(cells[view.index]).extend(1.0);
    }
}

fn sync_hud_values(game: Res<Game>, mut query: Query<(&HudValue, &mut TextSpan)>) {
    if !game.is_changed() {
        return;
    }
    for (value, mut span) in &mut query {
        **span = match value {
            HudValue::Score => format!("{}", game.score),
            HudValue::Level => format!("{}", game.level),
        };
    }
}

fn reset_score_attempt(mut attempt: ResMut<ScoreAttempt>) {
    *attempt = ScoreAttempt::AwaitingName;
}

fn submit_score(
    mut keyboard: ResMut<ButtonInput<KeyCode>>,
    input_focus: Res<InputFocus>,
    mut name_inputs: Query<&mut EditableText, With<ScoreNameInput>>,
    game: Res<Game>,
    mut attempt: ResMut<ScoreAttempt>,
    mut settings: ResMut<ScoreboardSettings>,
    mut commands: Commands,
) {
    if *attempt != ScoreAttempt::AwaitingName
        || !(keyboard.just_pressed(KeyCode::Enter) || keyboard.just_pressed(KeyCode::NumpadEnter))
    {
        return;
    }
    let Some(focused) = input_focus.get() else {
        return;
    };
    let Ok(input) = name_inputs.get_mut(focused) else {
        return;
    };
    let name = normalize_score_name(&input.value().into_iter().collect::<String>());

    // The name input is only shown for a qualifying score, so this inserts.
    if insert_score(&mut settings.entries, &name, game.score) {
        commands.queue(SaveSettingsDeferred(Duration::from_millis(100)));
        *attempt = ScoreAttempt::Saved;
        // Consume the press so it cannot also activate a menu button once the
        // input is replaced by the TRY AGAIN / EXIT overlay.
        keyboard.clear_just_pressed(KeyCode::Enter);
        keyboard.clear_just_pressed(KeyCode::NumpadEnter);
    }
}

fn load_scoreboard(mut settings: ResMut<ScoreboardSettings>) {
    let mut entries = settings.entries.clone();
    for entry in &mut entries {
        entry.name = normalize_score_name(&entry.name);
    }
    entries.sort_by(|left, right| right.score.cmp(&left.score));
    entries.truncate(SCOREBOARD_LIMIT);
    if settings.entries != entries {
        settings.entries = entries;
    }
}

// ============================
// Pause UI
// ============================

#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Hash, States)]
enum AppState {
    #[default]
    MainMenu,
    Paused,
    InGame,
    GameOver,
}

fn spawn_menu_overlay(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
    title: &str,
    extra_content: impl FnOnce(&mut bevy::ecs::hierarchy::ChildSpawnerCommands),
    buttons: impl IntoIterator<Item = (&'static str, MenuButtonAction)>,
) -> Entity {
    commands
        .spawn((
            PauseMenu,
            Node {
                position_type: PositionType::Absolute,
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                flex_direction: FlexDirection::Column,
                row_gap: px(12),
                overflow: Overflow::visible(),
                ..default()
            },
        ))
        .with_children(|parent| {
            parent.spawn((
                Mesh2d(meshes.add(Rectangle::new(PLAYFIELD_SIZE.x / 2., PLAYFIELD_SIZE.y))),
                MeshMaterial2d(materials.add(ColorMaterial {
                    color: Color::linear_rgba(0., 0., 1., 0.3),
                    alpha_mode: AlphaMode2d::Blend,
                    ..default()
                })),
                Transform::from_xyz(CONTENT_CENTER.x, CONTENT_CENTER.y, -0.05),
            ));
            parent.spawn((
                Text::new(title),
                TextShadow::default(),
                TextFont {
                    font_size: FontSize::Px(96.0),
                    ..default()
                },
                TextLayout::justify(Justify::Center),
                Visibility::Visible,
            ));
            extra_content(parent);
            for (index, (label, action)) in buttons.into_iter().enumerate() {
                parent.spawn(menu_button(index, label, action));
            }
        })
        .id()
}

fn menu_button(index: usize, label: &str, action: MenuButtonAction) -> impl Bundle {
    (
        Button,
        ActivateOnPress,
        Hovered::default(),
        action,
        MenuItem { index },
        Text::new(label),
        Node {
            width: px(MENU_BUTTON_WIDTH),
            ..default()
        },
        TextShadow::default(),
        TextFont {
            font_size: FontSize::Px(96.0),
            ..default()
        },
        TextLayout::justify(Justify::Center),
        Visibility::Visible,
    )
}

fn prepare_main_menu_overlay(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    spawn_menu_overlay(
        &mut commands,
        &mut meshes,
        &mut materials,
        "TETRUST",
        |_| {},
        [
            ("START", MenuButtonAction::Start),
            ("EXIT", MenuButtonAction::Exit),
        ],
    );
}

fn prepare_pause_menu_overlay(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
) {
    spawn_menu_overlay(
        &mut commands,
        &mut meshes,
        &mut materials,
        "PAUSED",
        |_| {},
        [
            ("CONTINUE", MenuButtonAction::Continue),
            ("RESTART", MenuButtonAction::Restart),
            ("EXIT", MenuButtonAction::Exit),
        ],
    );
}

fn cleanup_menu_overlay(mut commands: Commands, query: Query<Entity, With<PauseMenu>>) {
    for label in query {
        commands.entity(label).despawn();
    }
}

fn reset_menu_selection(mut selection: ResMut<MenuSelection>) {
    selection.index = 0;
}

fn apply_menu_action(
    action: MenuButtonAction,
    commands: &mut Commands,
    app_exit_writer: &mut MessageWriter<AppExit>,
    next_state: &mut NextState<AppState>,
    time: &mut Time<Virtual>,
    game: &mut Game,
    timer: &mut GravityTimer,
    queue: &mut ActionQueue,
) {
    match action {
        MenuButtonAction::Start | MenuButtonAction::Restart => {
            *game = Game::default();
            timer.0 = Timer::from_seconds(START_LINE_DROP_DURATION, TimerMode::Repeating);
            queue.0.clear();
            commands.run_system_cached(spawn_first_piece);
            next_state.set(AppState::InGame);
            time.unpause();
        }
        MenuButtonAction::Continue => {
            next_state.set(AppState::InGame);
            time.unpause();
        }
        MenuButtonAction::Exit => {
            #[cfg(not(target_arch = "wasm32"))]
            commands.queue(SaveSettingsSync::IfChanged);
            app_exit_writer.write(AppExit::Success);
        }
    }
}

fn menu_action(
    activate: On<Activate>,
    actions: Query<&MenuButtonAction>,
    mut commands: Commands,
    mut app_exit_writer: MessageWriter<AppExit>,
    mut next_state: ResMut<NextState<AppState>>,
    mut time: ResMut<Time<Virtual>>,
    mut game: ResMut<Game>,
    mut timer: ResMut<GravityTimer>,
    mut queue: ResMut<ActionQueue>,
) {
    let Ok(action) = actions.get(activate.entity) else {
        return;
    };
    apply_menu_action(
        *action,
        &mut commands,
        &mut app_exit_writer,
        &mut next_state,
        &mut time,
        &mut game,
        &mut timer,
        &mut queue,
    );
}
const NORMAL_BUTTON: Color = Color::srgb(0.15, 0.15, 0.15);
const SELECTED_BUTTON: Color = Color::srgb(0.25, 0.65, 0.25);
const PRESSED_BUTTON: Color = Color::srgb(0.35, 0.75, 0.35);
const MENU_BUTTON_WIDTH: f32 = 480.;

fn sync_menu_hover(
    mut selection: ResMut<MenuSelection>,
    hovered: Query<(&MenuItem, &Hovered), (Changed<Hovered>, With<Button>)>,
) {
    for (item, hovered) in &hovered {
        if hovered.get() {
            selection.index = item.index;
        }
    }
}

fn menu_keyboard(
    keyboard: Res<ButtonInput<KeyCode>>,
    mut selection: ResMut<MenuSelection>,
    buttons: Query<(Entity, &MenuItem), With<Button>>,
    input_focus: Option<Res<InputFocus>>,
    name_inputs: Query<(), With<ScoreNameInput>>,
    mut commands: Commands,
) {
    if input_focus
        .and_then(|focus| focus.get())
        .is_some_and(|focused| name_inputs.get(focused).is_ok())
    {
        return;
    }

    let count = buttons.iter().count();
    if count == 0 {
        return;
    }
    if selection.index >= count {
        selection.index %= count;
    }

    if keyboard.just_pressed(KeyCode::ArrowUp) || keyboard.just_pressed(KeyCode::KeyW) {
        selection.index = (selection.index + count - 1) % count;
    }
    if keyboard.just_pressed(KeyCode::ArrowDown) || keyboard.just_pressed(KeyCode::KeyS) {
        selection.index = (selection.index + 1) % count;
    }
    let activated = keyboard.just_pressed(KeyCode::Enter)
        || keyboard.just_pressed(KeyCode::NumpadEnter)
        || keyboard.just_pressed(KeyCode::Space);
    if activated
        && let Some((entity, _)) = buttons
            .iter()
            .find(|(_, item)| item.index == selection.index)
    {
        commands.trigger(Activate { entity });
    }
}

fn button_system(
    selection: Res<MenuSelection>,
    mut buttons: Query<(&MenuItem, Has<Pressed>, &mut BackgroundColor), With<Button>>,
) {
    for (item, pressed, mut background_color) in &mut buttons {
        let color = match (pressed, item.index == selection.index) {
            (true, _) => PRESSED_BUTTON,
            (_, true) => SELECTED_BUTTON,
            (_, false) => NORMAL_BUTTON,
        };
        if background_color.0 != color {
            background_color.0 = color;
        }
    }
}

/// Which game-over overlay is shown: `Entry` prompts for a name (input +
/// scoreboard, no buttons); `Done` shows the scoreboard with TRY AGAIN / EXIT.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
enum GameOverLayout {
    Entry,
    Done,
}

fn game_over_layout(entries: &[ScoreEntry], score: u64, attempt: ScoreAttempt) -> GameOverLayout {
    if attempt == ScoreAttempt::AwaitingName && qualifies_for_scoreboard(entries, score) {
        GameOverLayout::Entry
    } else {
        GameOverLayout::Done
    }
}

fn game_over_notice(layout: GameOverLayout, attempt: ScoreAttempt) -> &'static str {
    match (layout, attempt) {
        (GameOverLayout::Entry, _) => "Press Enter to save your score.",
        (GameOverLayout::Done, ScoreAttempt::Saved) => "High score saved.",
        (GameOverLayout::Done, ScoreAttempt::AwaitingName) => "Your score did not make the top 10.",
    }
}

fn spawn_name_input_row(parent: &mut bevy::ecs::hierarchy::ChildSpawnerCommands) {
    parent
        .spawn(Node {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: px(12),
            ..default()
        })
        .with_children(|row| {
            row.spawn((
                Text::new("Name: "),
                TextFont {
                    font_size: FontSize::Px(40.),
                    ..default()
                },
            ));
            row.spawn((
                Node {
                    width: px(320),
                    height: px(56),
                    padding: px(8).all(),
                    border: px(2).all(),
                    ..default()
                },
                TextInput,
                EditableText {
                    max_characters: Some(MAX_SCORE_NAME_CHARS),
                    visible_width: Some(MAX_SCORE_NAME_CHARS as f32),
                    allow_newlines: false,
                    ..default()
                },
                TextCursorStyle::default(),
                TextLayout::no_wrap(),
                TextFont {
                    font_size: FontSize::Px(36.),
                    ..default()
                },
                TextColor(Color::WHITE),
                BorderColor::all(Color::WHITE),
                BackgroundColor(Color::srgb(0.08, 0.08, 0.08)),
                AutoFocus,
                ScoreNameInput,
            ));
        });
}

fn spawn_game_over_overlay(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<ColorMaterial>,
    game: &Game,
    settings: &ScoreboardSettings,
    attempt: ScoreAttempt,
    layout: GameOverLayout,
) {
    let buttons: Vec<(&'static str, MenuButtonAction)> = match layout {
        GameOverLayout::Entry => Vec::new(),
        GameOverLayout::Done => vec![
            ("TRY AGAIN", MenuButtonAction::Restart),
            ("EXIT", MenuButtonAction::Exit),
        ],
    };
    let entity = spawn_menu_overlay(
        commands,
        meshes,
        materials,
        format!("GAME OVER :(\nYour Score: {}", game.score).as_str(),
        |parent| {
            if layout == GameOverLayout::Entry {
                spawn_name_input_row(parent);
            }
            parent.spawn((
                Text::new(format_scoreboard(&settings.entries)),
                TextFont {
                    font_size: FontSize::Px(24.),
                    ..default()
                },
                TextLayout::justify(Justify::Center),
            ));
            parent.spawn((
                Text::new(game_over_notice(layout, attempt)),
                TextFont {
                    font_size: FontSize::Px(20.),
                    ..default()
                },
                TextLayout::justify(Justify::Center),
            ));
        },
        buttons,
    );
    commands.entity(entity).insert(layout);
}

/// Keep the game-over overlay in sync with the current layout, rebuilding it
/// only when the layout changes (entering game over, or submitting a name).
fn sync_game_over_overlay(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    game: Res<Game>,
    settings: Res<ScoreboardSettings>,
    attempt: Res<ScoreAttempt>,
    current: Query<(Entity, &GameOverLayout), With<PauseMenu>>,
) {
    let layout = game_over_layout(&settings.entries, game.score, *attempt);
    if let Ok((entity, current_layout)) = current.single() {
        if *current_layout == layout {
            return;
        }
        commands.entity(entity).despawn();
    }
    spawn_game_over_overlay(
        &mut commands,
        &mut meshes,
        &mut materials,
        &game,
        &settings,
        *attempt,
        layout,
    );
}

fn toggle_pause(
    current_state: Res<State<AppState>>,
    mut next_state: ResMut<NextState<AppState>>,
    mut time: ResMut<Time<Virtual>>,
) {
    match **current_state {
        AppState::InGame => {
            next_state.set(AppState::Paused);
            time.toggle();
        }
        AppState::Paused => {
            next_state.set(AppState::InGame);
            time.toggle();
        }
        _ => {}
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn on_window_close(
    mut close_requests: MessageReader<WindowCloseRequested>,
    mut commands: Commands,
    mut app_exit: MessageWriter<AppExit>,
) {
    if close_requests.read().next().is_some() {
        commands.queue(SaveSettingsSync::IfChanged);
        app_exit.write(AppExit::Success);
    }
}

// ============================
// Plugin
// ============================

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum UpdateSet {
    Window,
    Gameplay,
    Views,
    Scoreboard,
    Menus,
}

#[derive(Default)]
pub struct TetrustPlugin {
    pub skip_menu: bool,
}

impl PluginGroup for TetrustPlugin {
    fn build(self) -> PluginGroupBuilder {
        PluginGroupBuilder::start::<Self>()
            .add(GameplayPlugin {
                skip_menu: self.skip_menu,
            })
            .add(ViewPlugin)
            .add(ScoreboardPlugin)
            .add(MenuPlugin)
    }
}

struct GameplayPlugin {
    skip_menu: bool,
}

impl Plugin for GameplayPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                UpdateSet::Window,
                UpdateSet::Gameplay,
                UpdateSet::Views,
                UpdateSet::Scoreboard,
                UpdateSet::Menus,
            )
                .chain(),
        );
        app.init_state::<AppState>();
        app.init_resource::<Game>();
        app.init_resource::<ActionQueue>();
        app.init_resource::<KeyRepeat>();
        app.insert_resource(GravityTimer(Timer::from_seconds(
            START_LINE_DROP_DURATION,
            TimerMode::Repeating,
        )));

        if self.skip_menu {
            app.add_systems(Startup, spawn_first_piece.after(setup));
            app.world_mut()
                .resource_mut::<NextState<AppState>>()
                .set(AppState::InGame);
        }

        app.add_systems(
            Update,
            (collect_actions, simulate)
                .chain()
                .run_if(in_state(AppState::InGame))
                .in_set(UpdateSet::Gameplay),
        );
    }
}

struct ViewPlugin;

impl Plugin for ViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup);
        app.add_systems(Update, fit_content_to_window.in_set(UpdateSet::Window));
        app.add_systems(OnEnter(AppState::InGame), hide_cursor);
        app.add_systems(OnExit(AppState::InGame), show_cursor);
        app.add_systems(
            Update,
            (
                sync_board_views,
                sync_active_views,
                sync_preview_views,
                sync_hud_values,
            )
                .chain()
                .in_set(UpdateSet::Views),
        );
    }
}

struct ScoreboardPlugin;

impl Plugin for ScoreboardPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ScoreAttempt>();
        app.add_systems(Startup, load_scoreboard);
        app.add_systems(
            Update,
            submit_score
                .run_if(in_state(AppState::GameOver))
                .in_set(UpdateSet::Scoreboard),
        );
    }
}

struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MenuSelection>();
        app.add_observer(menu_action);
        app.add_systems(
            OnEnter(AppState::MainMenu),
            (reset_menu_selection, prepare_main_menu_overlay).chain(),
        );
        app.add_systems(
            OnEnter(AppState::Paused),
            (reset_menu_selection, prepare_pause_menu_overlay).chain(),
        );
        app.add_systems(OnEnter(AppState::InGame), cleanup_menu_overlay);
        app.add_systems(
            OnEnter(AppState::GameOver),
            (reset_menu_selection, reset_score_attempt).chain(),
        );

        let menu_open = in_state(AppState::MainMenu)
            .or_else(in_state(AppState::Paused))
            .or_else(in_state(AppState::GameOver));
        app.add_systems(
            Update,
            (
                toggle_pause.run_if(input_just_pressed(KeyCode::Escape)),
                sync_game_over_overlay.run_if(in_state(AppState::GameOver)),
                (sync_menu_hover, menu_keyboard, button_system)
                    .chain()
                    .run_if(menu_open),
            )
                .chain()
                .in_set(UpdateSet::Menus),
        );
        #[cfg(not(target_arch = "wasm32"))]
        app.add_systems(Update, on_window_close.in_set(UpdateSet::Menus));
    }
}

fn main() {
    #[cfg(target_arch = "wasm32")]
    let window_plugin = WindowPlugin {
        primary_window: Some(Window {
            fit_canvas_to_parent: true,
            ..default()
        }),
        ..default()
    };
    #[cfg(not(target_arch = "wasm32"))]
    let window_plugin = WindowPlugin {
        exit_condition: ExitCondition::DontExit,
        ..default()
    };

    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(window_plugin));
    app.register_type::<ScoreEntry>()
        .register_type::<ScoreboardSettings>()
        .add_plugins(SettingsPlugin::new("com.gyatskov.tetrust"));
    app.add_plugins(EntropyPlugin::<WyRand>::default())
        .add_plugins(TetrustPlugin {
            skip_menu: std::env::args().any(|arg| arg == "--start"),
        })
        .run();
}

// ============================
// Tests
// ============================
#[cfg(test)]
mod tests;
