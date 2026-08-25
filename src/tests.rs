use bevy::math::{I8Vec2, Vec2};
use bevy_rand::plugin::EntropyPlugin;
use bevy_rand::prelude::WyRand;

use crate::*;

// ============================
// Tests extracted from main.rs
// ============================

#[test]
fn test_can_place() {
    let board: Board = [[None; BOARD_WIDTH]; BOARD_HEIGHT];

    // Horizontal I: x must be 1..=7 at y=0
    for x in 1i8..=7i8 {
        let piece = Piece {
            tetromino: Tetromino::I,
            origin: I8Vec2::new(x, 0),
            rotation: Rotation::R0,
        };
        assert!(can_place(&board, &piece), "I R0 at x={x}");
    }
    for x in [0i8, 8, 9, 10] {
        let piece = Piece {
            tetromino: Tetromino::I,
            origin: I8Vec2::new(x, 0),
            rotation: Rotation::R0,
        };
        assert!(!can_place(&board, &piece), "I R0 at x={x}");
    }

    // Vertical I at y=0 invalid, y>=1 fine
    for x in 0i8..10i8 {
        let piece = Piece {
            tetromino: Tetromino::I,
            origin: I8Vec2::new(x, 0),
            rotation: Rotation::R90,
        };
        assert!(!can_place(&board, &piece), "I R90 y=0 x={x}");
    }
    for x in 0i8..10i8 {
        let piece = Piece {
            tetromino: Tetromino::I,
            origin: I8Vec2::new(x, 1),
            rotation: Rotation::R90,
        };
        assert!(can_place(&board, &piece), "I R90 y=1 x={x}");
    }

    // J R0: x 0..=7 ok, 8+ blocked
    for x in 0i8..=7i8 {
        let piece = Piece {
            tetromino: Tetromino::J,
            origin: I8Vec2::new(x, 0),
            rotation: Rotation::R0,
        };
        assert!(can_place(&board, &piece), "J R0 x={x}");
    }
    for x in [8i8, 9, 10] {
        let piece = Piece {
            tetromino: Tetromino::J,
            origin: I8Vec2::new(x, 0),
            rotation: Rotation::R0,
        };
        assert!(!can_place(&board, &piece), "J R0 x={x}");
    }

    // J R270 at x=9 blocked regardless of y
    for y in 0i8..20i8 {
        let piece = Piece {
            tetromino: Tetromino::J,
            origin: I8Vec2::new(9, y),
            rotation: Rotation::R270,
        };
        assert!(!can_place(&board, &piece), "J R270 y={y}");
    }
}

#[test]
fn test_spawn_blocked_triggers_game_over() {
    use bevy::state::app::StatesPlugin;

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(StatesPlugin)
        .add_plugins(EntropyPlugin::<WyRand>::default());
    app.init_state::<AppState>();
    app.init_resource::<Game>();
    app.init_resource::<ActionQueue>();
    app.insert_resource(GravityTimer(Timer::from_seconds(
        0.001,
        TimerMode::Repeating,
    )));
    app.add_systems(Update, simulate);
    app.add_systems(Startup, spawn_first_piece);

    // Block spawn cell (origin) so every new piece fails to place
    app.world_mut().resource_mut::<Game>().board[SPAWN_ORIGIN.y as usize]
        [SPAWN_ORIGIN.x as usize] = Some(Tetromino::T);

    app.update();
    std::thread::sleep(std::time::Duration::from_millis(20));
    app.update();
    // Third update applies the pending state transition
    app.update();

    let state = app.world().resource::<State<AppState>>();
    assert_eq!(*state.get(), AppState::GameOver, "full board must end game");
    assert!(app.world().resource::<Game>().active_piece.is_none());
}

#[test]
fn test_gravity_moves_piece_down() {
    use bevy::state::app::StatesPlugin;

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(StatesPlugin)
        .add_plugins(EntropyPlugin::<WyRand>::default());
    app.init_state::<AppState>();
    app.init_resource::<Game>();
    app.init_resource::<ActionQueue>();
    app.insert_resource(GravityTimer(Timer::from_seconds(
        0.001,
        TimerMode::Repeating,
    )));
    app.add_systems(Update, simulate);
    app.add_systems(Startup, spawn_first_piece);

    app.update();
    let start_y = app
        .world()
        .resource::<Game>()
        .active_piece
        .unwrap()
        .origin
        .y;

    std::thread::sleep(std::time::Duration::from_millis(20));
    app.update();

    let end_y = app
        .world()
        .resource::<Game>()
        .active_piece
        .unwrap()
        .origin
        .y;
    assert!(end_y < start_y, "piece must fall: {start_y} -> {end_y}");
}

#[test]
fn test_hard_drop_ends_turn_before_later_actions() {
    use bevy::state::app::StatesPlugin;

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(StatesPlugin)
        .add_plugins(EntropyPlugin::<WyRand>::default());
    app.init_state::<AppState>();
    app.init_resource::<Game>();
    app.init_resource::<ActionQueue>();
    app.insert_resource(GravityTimer(Timer::from_seconds(
        100.0,
        TimerMode::Repeating,
    )));
    app.add_systems(Update, simulate);

    app.world_mut().resource_mut::<Game>().active_piece = Some(Piece {
        tetromino: Tetromino::O,
        origin: SPAWN_ORIGIN,
        rotation: Rotation::R0,
    });
    app.world_mut().resource_mut::<ActionQueue>().0 =
        vec![BasicAction::HardDrop, BasicAction::Left];

    app.update();

    let game = app.world().resource::<Game>();
    let piece = game
        .active_piece
        .expect("hard drop must lock and spawn a new piece");
    assert_eq!(
        piece.origin, SPAWN_ORIGIN,
        "a queued Left after HardDrop must not move the newly spawned piece"
    );
}

#[test]
fn test_key_repeat_accelerates_and_caps() {
    // Speed increases in steps: each interval is shorter than the previous.
    for pair in REPEAT_INTERVALS.windows(2) {
        assert!(pair[1] < pair[0]);
    }

    let mut repeat = KeyRepeat::default();
    repeat.press(KeyCode::KeyA);
    // No repeat before the initial delay elapses.
    assert!(!repeat.tick(KeyCode::KeyA, REPEAT_INTERVALS[0] * 0.5));
    assert!(repeat.tick(KeyCode::KeyA, REPEAT_INTERVALS[0] * 0.5));
    // Each further step fires after its (shorter) interval.
    for interval in &REPEAT_INTERVALS[1..] {
        assert!(repeat.tick(KeyCode::KeyA, *interval));
    }
    // Maximum speed is sustained at the final interval.
    let max_speed = *REPEAT_INTERVALS.last().unwrap();
    assert!(repeat.tick(KeyCode::KeyA, max_speed));
    assert!(repeat.tick(KeyCode::KeyA, max_speed));
    // Releasing stops repeats.
    repeat.release(KeyCode::KeyA);
    assert!(!repeat.tick(KeyCode::KeyA, 1.0));
}

#[test]
fn test_collect_actions_repeats_held_movement_key() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    app.init_resource::<ButtonInput<KeyCode>>();
    app.init_resource::<ActionQueue>();
    app.init_resource::<KeyRepeat>();
    app.insert_resource(Time::<Virtual>::default());

    fn frame(app: &mut App, delta: f32) -> Vec<BasicAction> {
        app.world_mut()
            .resource_mut::<Time<Virtual>>()
            .advance_by(Duration::from_secs_f32(delta));
        app.world_mut().run_system_cached(collect_actions).unwrap();
        app.world().resource::<ActionQueue>().0.clone()
    }

    // A fresh press fires immediately.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyA);
    assert_eq!(frame(&mut app, 0.016), vec![BasicAction::Left]);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .clear_just_pressed(KeyCode::KeyA);

    // Held: nothing during the initial delay, then repeats keep coming.
    assert_eq!(frame(&mut app, 0.10), vec![]);
    assert_eq!(frame(&mut app, 0.30), vec![BasicAction::Left]);
    assert_eq!(frame(&mut app, 0.20), vec![BasicAction::Left]);
    assert_eq!(frame(&mut app, 0.20), vec![BasicAction::Left]);

    // Releasing stops repeats.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(KeyCode::KeyA);
    assert_eq!(frame(&mut app, 0.20), vec![]);
    assert_eq!(frame(&mut app, 0.20), vec![]);

    // Hard drop fires once per press and does not auto-repeat while held.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Space);
    assert_eq!(frame(&mut app, 0.016), vec![BasicAction::HardDrop]);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .clear_just_pressed(KeyCode::Space);
    assert_eq!(frame(&mut app, 0.30), vec![]);
}

#[test]
fn test_content_fits_window_with_preserved_aspect() {
    let window_sizes = [
        Vec2::new(1280., 720.),
        Vec2::new(1920., 1080.),
        Vec2::new(850., 1000.),
        Vec2::new(425., 500.),
        Vec2::new(300., 200.),
        Vec2::new(2000., 950.),
    ];
    let content_aspect = CONTENT_SIZE.x / CONTENT_SIZE.y;
    for window in window_sizes {
        let scale = content_scale_for_window(window);
        let scaled = CONTENT_SIZE * scale;
        assert!(
            scaled.x <= window.x + f32::EPSILON && scaled.y <= window.y + f32::EPSILON,
            "content {scaled:?} must fit window {window:?}"
        );
        let touches = (scaled.x - window.x).abs() < f32::EPSILON
            || (scaled.y - window.y).abs() < f32::EPSILON;
        assert!(
            scale >= 1.0 || touches,
            "content {scaled:?} must touch window {window:?} when scaled down"
        );
        let aspect = scaled.x / scaled.y;
        assert!(
            (aspect - content_aspect).abs() < f32::EPSILON,
            "aspect {aspect} must equal {content_aspect}"
        );
    }
    assert_eq!(content_scale_for_window(Vec2::new(4000., 3000.)), 1.0);
    assert!((content_scale_for_window(Vec2::new(600., 500.)) - 0.5).abs() < f32::EPSILON);
}

#[test]
fn test_cursor_hidden_only_during_gameplay() {
    use bevy::state::app::StatesPlugin;

    let mut app = App::new();
    app.add_plugins(MinimalPlugins).add_plugins(StatesPlugin);
    app.init_state::<AppState>();
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    app.add_systems(OnEnter(AppState::InGame), hide_cursor);
    app.add_systems(OnExit(AppState::InGame), show_cursor);

    fn enter(app: &mut App, state: AppState) {
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(state);
        app.update();
        app.update();
    }
    fn cursor_visible(app: &mut App) -> bool {
        app.world_mut()
            .query::<&CursorOptions>()
            .iter(app.world())
            .next()
            .unwrap()
            .visible
    }

    assert!(cursor_visible(&mut app));
    enter(&mut app, AppState::InGame);
    assert!(
        !cursor_visible(&mut app),
        "cursor must hide during gameplay"
    );
    enter(&mut app, AppState::Paused);
    assert!(cursor_visible(&mut app), "cursor must show while paused");
    enter(&mut app, AppState::InGame);
    assert!(!cursor_visible(&mut app));
    enter(&mut app, AppState::GameOver);
    assert!(cursor_visible(&mut app), "cursor must show on game over");
    enter(&mut app, AppState::MainMenu);
    assert!(cursor_visible(&mut app));
}

#[test]
fn test_menu_keyboard_navigation_and_activation() {
    #[derive(Resource, Default)]
    struct Activated(Vec<Entity>);

    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    app.init_resource::<ButtonInput<KeyCode>>();
    app.init_resource::<MenuSelection>();
    app.init_resource::<Activated>();
    app.add_systems(Update, menu_keyboard);
    app.add_observer(|activate: On<Activate>, mut activated: ResMut<Activated>| {
        activated.0.push(activate.entity);
    });

    app.world_mut()
        .spawn((Button, MenuItem { index: 0 }, MenuButtonAction::Exit));
    let continue_button = app
        .world_mut()
        .spawn((Button, MenuItem { index: 1 }, MenuButtonAction::Continue))
        .id();

    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ArrowDown);
    app.update();
    assert_eq!(app.world().resource::<MenuSelection>().index, 1);
    assert!(
        app.world().resource::<Activated>().0.is_empty(),
        "navigation must not activate a button"
    );

    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .clear_just_pressed(KeyCode::ArrowDown);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Enter);
    app.update();
    assert_eq!(
        app.world().resource::<Activated>().0,
        vec![continue_button],
        "Enter must activate the selected button through the Activate path"
    );
}

#[test]
fn test_menu_hover_selects_entry() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    app.init_resource::<MenuSelection>();
    app.add_systems(Update, sync_menu_hover);

    let hovered = app
        .world_mut()
        .spawn((
            Button,
            MenuItem { index: 1 },
            MenuButtonAction::Continue,
            Hovered::default(),
        ))
        .id();
    app.update();

    app.world_mut().entity_mut(hovered).insert(Hovered(true));
    app.update();
    assert_eq!(app.world().resource::<MenuSelection>().index, 1);

    app.world_mut().entity_mut(hovered).insert(Hovered(false));
    app.update();
    assert_eq!(
        app.world().resource::<MenuSelection>().index,
        1,
        "leaving a button must not clear the selection"
    );
}

#[test]
fn test_compact_rows() {
    let mut board: Board = [[None; BOARD_WIDTH]; BOARD_HEIGHT];
    // Fill rows 0 and 2 completely
    board[0].iter_mut().for_each(|c| *c = Some(Tetromino::T));
    board[2].iter_mut().for_each(|c| *c = Some(Tetromino::I));
    board[1][0] = Some(Tetromino::O);
    let cleared = compact_rows(&mut board);
    assert_eq!(cleared, 2);
    assert_eq!(board[0][0], Some(Tetromino::O));
    assert!(board[1].iter().all(Option::is_none));
}

#[test]
fn test_scoreboard_keeps_top_ten_scores_in_order() {
    let mut entries = Vec::new();
    for score in 0..SCOREBOARD_LIMIT as u64 {
        assert!(insert_score(&mut entries, "PLAYER", score * 100));
    }

    assert!(!insert_score(&mut entries, "LOW", 0));
    assert!(insert_score(&mut entries, "NEW", 1000));
    assert_eq!(entries.len(), SCOREBOARD_LIMIT);
    assert_eq!(entries[0].name, "NEW");
    assert_eq!(entries[0].score, 1000);
    assert_eq!(entries[9].score, 100);
}

#[test]
fn test_scoreboard_normalizes_names() {
    assert_eq!(normalize_score_name("  PLAYER\n "), "PLAYER");
    assert_eq!(normalize_score_name(""), "PLAYER");
    assert_eq!(
        normalize_score_name("12345678901234567"),
        "1234567890123456"
    );
}

#[test]
fn test_load_scoreboard_normalizes_sorts_and_limits_entries() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    app.insert_resource(ScoreboardSettings {
        entries: (0..12)
            .map(|score| ScoreEntry {
                name: if score == 11 {
                    "  PLAYER\n".to_owned()
                } else {
                    format!("PLAYER{score}")
                },
                score,
            })
            .collect(),
    });
    app.add_systems(Update, load_scoreboard);
    app.update();

    let entries = &app.world().resource::<ScoreboardSettings>().entries;
    assert_eq!(entries.len(), SCOREBOARD_LIMIT);
    assert_eq!(entries[0].score, 11);
    assert_eq!(entries[0].name, "PLAYER");
    assert_eq!(entries[9].score, 2);
    assert_eq!(entries[9].name, "PLAYER2");
}

#[test]
fn test_qualifies_for_scoreboard() {
    let mut entries = Vec::new();
    // A zero score never qualifies, even with room on the board.
    assert!(!qualifies_for_scoreboard(&entries, 0));
    assert!(qualifies_for_scoreboard(&entries, 1));
    for score in 1..=SCOREBOARD_LIMIT as u64 {
        assert!(qualifies_for_scoreboard(&entries, score * 100));
        assert!(insert_score(&mut entries, "P", score * 100));
    }
    // Board is full (100..=1000); the lowest score is 100.
    assert!(!qualifies_for_scoreboard(&entries, 0));
    assert!(!qualifies_for_scoreboard(&entries, 100));
    assert!(qualifies_for_scoreboard(&entries, 101));
    assert!(qualifies_for_scoreboard(&entries, 2000));
}

#[test]
fn test_game_over_layout_and_notice() {
    let empty: Vec<ScoreEntry> = Vec::new();
    assert_eq!(
        game_over_layout(&empty, 100, ScoreAttempt::AwaitingName),
        GameOverLayout::Entry
    );
    assert_eq!(
        game_over_notice(GameOverLayout::Entry, ScoreAttempt::AwaitingName),
        "Press Enter to save your score."
    );
    assert_eq!(
        game_over_layout(&empty, 100, ScoreAttempt::Saved),
        GameOverLayout::Done
    );
    assert_eq!(
        game_over_notice(GameOverLayout::Done, ScoreAttempt::Saved),
        "High score saved."
    );

    let full: Vec<ScoreEntry> = (0..SCOREBOARD_LIMIT as u64)
        .map(|i| ScoreEntry {
            name: "P".to_owned(),
            score: 200 - i,
        })
        .collect();
    assert_eq!(
        game_over_layout(&full, 100, ScoreAttempt::AwaitingName),
        GameOverLayout::Done
    );
    assert_eq!(
        game_over_notice(GameOverLayout::Done, ScoreAttempt::AwaitingName),
        "Your score did not make the top 10."
    );
    assert_eq!(
        game_over_layout(&full, 300, ScoreAttempt::AwaitingName),
        GameOverLayout::Entry
    );
}

#[test]
fn test_two_game_over_rounds_reset_notice_and_keep_saved_entries() {
    use bevy::asset::AssetPlugin;
    use bevy::state::app::StatesPlugin;

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(AssetPlugin::default())
        .add_plugins(StatesPlugin);
    app.init_asset::<Mesh>();
    app.init_asset::<ColorMaterial>();
    app.init_state::<AppState>();
    app.init_resource::<ScoreboardSettings>();
    app.init_resource::<ScoreAttempt>();
    app.init_resource::<Game>();
    app.init_resource::<MenuSelection>();
    app.init_resource::<ButtonInput<KeyCode>>();
    app.init_resource::<InputFocus>();

    app.add_systems(OnEnter(AppState::GameOver), reset_score_attempt);
    app.add_systems(OnEnter(AppState::InGame), cleanup_menu_overlay);
    app.add_systems(
        Update,
        (submit_score, sync_game_over_overlay)
            .chain()
            .run_if(in_state(AppState::GameOver)),
    );

    fn enter(app: &mut App, state: AppState) {
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(state);
        app.update();
        app.update();
    }
    fn texts(app: &mut App) -> Vec<String> {
        let mut query = app.world_mut().query::<&Text>();
        query.iter(app.world()).map(|text| text.0.clone()).collect()
    }
    fn count_with<T: Component>(app: &mut App) -> usize {
        let mut query = app.world_mut().query_filtered::<Entity, With<T>>();
        query.iter(app.world()).count()
    }

    // Round 1: a qualifying score shows only the input and scoreboard.
    app.world_mut().resource_mut::<Game>().score = 5000;
    enter(&mut app, AppState::GameOver);
    assert_eq!(
        *app.world().resource::<ScoreAttempt>(),
        ScoreAttempt::AwaitingName
    );
    assert_eq!(count_with::<ScoreNameInput>(&mut app), 1);
    assert_eq!(
        count_with::<Button>(&mut app),
        0,
        "entry must show no buttons"
    );
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "Press Enter to save your score.")
    );

    // Submitting the name switches to the scoreboard plus buttons.
    let mut input_query = app
        .world_mut()
        .query_filtered::<Entity, With<ScoreNameInput>>();
    let input = input_query.iter(app.world()).next().unwrap();
    app.world_mut()
        .get_mut::<EditableText>(input)
        .unwrap()
        .editor_mut()
        .set_text("ALICE");
    app.insert_resource(InputFocus::from_entity(input));
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Enter);
    app.update();
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .clear_just_pressed(KeyCode::Enter);
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .release(KeyCode::Enter);

    assert_eq!(*app.world().resource::<ScoreAttempt>(), ScoreAttempt::Saved);
    assert_eq!(count_with::<ScoreNameInput>(&mut app), 0);
    assert_eq!(
        count_with::<Button>(&mut app),
        2,
        "done shows TRY AGAIN and EXIT"
    );
    let round_one = texts(&mut app);
    assert!(round_one.iter().any(|text| text == "High score saved."));
    assert!(round_one.iter().any(|text| text.contains("ALICE")));
    assert_eq!(
        app.world().resource::<ScoreboardSettings>().entries.len(),
        1
    );

    // Round 2: a fresh attempt must reset the notice and keep saved entries.
    enter(&mut app, AppState::InGame);
    enter(&mut app, AppState::GameOver);
    assert_eq!(
        *app.world().resource::<ScoreAttempt>(),
        ScoreAttempt::AwaitingName
    );
    assert_eq!(count_with::<ScoreNameInput>(&mut app), 1);
    assert_eq!(count_with::<Button>(&mut app), 0);
    let round_two = texts(&mut app);
    assert!(
        round_two
            .iter()
            .any(|text| text == "Press Enter to save your score."),
        "a new game-over must prompt for a name, not reuse the saved notice"
    );
    assert!(
        round_two.iter().any(|text| text.contains("ALICE")),
        "saved entries persist across rounds"
    );
}

#[test]
fn test_non_qualifying_game_over_shows_buttons_immediately() {
    use bevy::asset::AssetPlugin;
    use bevy::state::app::StatesPlugin;

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(AssetPlugin::default())
        .add_plugins(StatesPlugin);
    app.init_asset::<Mesh>();
    app.init_asset::<ColorMaterial>();
    app.init_state::<AppState>();
    app.insert_resource(ScoreboardSettings {
        entries: (0..SCOREBOARD_LIMIT as u64)
            .map(|i| ScoreEntry {
                name: "P".to_owned(),
                score: 200 - i,
            })
            .collect(),
    });
    app.init_resource::<ScoreAttempt>();
    app.init_resource::<Game>();
    app.init_resource::<MenuSelection>();
    app.init_resource::<ButtonInput<KeyCode>>();
    app.init_resource::<InputFocus>();

    app.add_systems(OnEnter(AppState::GameOver), reset_score_attempt);
    app.add_systems(
        Update,
        (submit_score, sync_game_over_overlay)
            .chain()
            .run_if(in_state(AppState::GameOver)),
    );

    app.world_mut().resource_mut::<Game>().score = 100;
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::GameOver);
    app.update();
    app.update();

    let mut inputs = app
        .world_mut()
        .query_filtered::<Entity, With<ScoreNameInput>>();
    assert_eq!(
        inputs.iter(app.world()).count(),
        0,
        "no name input when not qualified"
    );
    let mut buttons = app.world_mut().query_filtered::<Entity, With<Button>>();
    assert_eq!(
        buttons.iter(app.world()).count(),
        2,
        "buttons show right away"
    );
    let mut texts = app.world_mut().query::<&Text>();
    assert!(
        texts
            .iter(app.world())
            .any(|text| text.0 == "Your score did not make the top 10.")
    );
}

#[test]
fn test_submit_enter_does_not_activate_try_again() {
    use bevy::asset::AssetPlugin;
    use bevy::state::app::StatesPlugin;

    #[derive(Resource, Default)]
    struct Activated(Vec<Entity>);

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(AssetPlugin::default())
        .add_plugins(StatesPlugin);
    app.init_asset::<Mesh>();
    app.init_asset::<ColorMaterial>();
    app.init_state::<AppState>();
    app.init_resource::<ScoreboardSettings>();
    app.init_resource::<ScoreAttempt>();
    app.init_resource::<Game>();
    app.init_resource::<MenuSelection>();
    app.init_resource::<ButtonInput<KeyCode>>();
    app.init_resource::<InputFocus>();
    app.init_resource::<Activated>();
    app.add_observer(|activate: On<Activate>, mut activated: ResMut<Activated>| {
        activated.0.push(activate.entity);
    });

    app.add_systems(
        OnEnter(AppState::GameOver),
        (reset_menu_selection, reset_score_attempt).chain(),
    );
    app.add_systems(OnEnter(AppState::InGame), cleanup_menu_overlay);
    app.add_systems(
        Update,
        (submit_score, sync_game_over_overlay, menu_keyboard)
            .chain()
            .run_if(in_state(AppState::GameOver)),
    );

    app.world_mut().resource_mut::<Game>().score = 5000;
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::GameOver);
    app.update();
    app.update();

    let mut input_query = app
        .world_mut()
        .query_filtered::<Entity, With<ScoreNameInput>>();
    let input = input_query.iter(app.world()).next().unwrap();
    app.world_mut()
        .get_mut::<EditableText>(input)
        .unwrap()
        .editor_mut()
        .set_text("ALICE");
    app.insert_resource(InputFocus::from_entity(input));

    // Submit the name with Enter, then advance to the frame where the Done
    // overlay (TRY AGAIN / EXIT) replaces the input.
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Enter);
    app.update();
    app.update();

    let mut buttons = app.world_mut().query_filtered::<Entity, With<Button>>();
    assert_eq!(
        buttons.iter(app.world()).count(),
        2,
        "the Done overlay must be shown after submitting"
    );
    assert!(
        app.world().resource::<Activated>().0.is_empty(),
        "the submitting Enter press must not also activate TRY AGAIN"
    );
}
