use bevy::prelude::*;
use bevy::render::mesh::shape;

// Game constants
const ARENA_SIZE: f32 = 200.0;
const TRAIL_THICKNESS: f32 = 0.18;
const TRAIL_HEIGHT: f32 = 0.5;
const BIKE_WIDTH: f32 = 0.4;
const BIKE_LENGTH: f32 = 0.8;
const BIKE_HEIGHT: f32 = 0.25;
const DEFAULT_SPEED: f32 = 15.0;
const MAX_SPEED_MULT_WHEN_GRINDING: f32 = 1.5;
const ACCEL_NEAR_WALL: f32 = 1.0; // m/s^2 when near/grinding
const DECEL_AWAY_WALL: f32 = 1.2; // m/s^2 when away
const HEALTH_MAX: f32 = 100.0;
const HEALTH_REGEN_PER_S: f32 = 12.0;
const HEALTH_LOSS_COEFF: f32 = 3.2; // scales with penetration*speed
const NEAR_WALL_DIST: f32 = 0.7; // threshold for "near wall"
const MIN_COLLIDABLE_LENGTH: f32 = 0.3; // minimum trail length before it can collide
// Turns are discrete; no need to store radians constant

// Trail axis
#[derive(Copy, Clone, PartialEq, Eq)]
enum Axis { X, Z }

#[derive(Component)]
struct Player;

#[derive(Component, Copy, Clone, PartialEq, Eq)]
enum MoveDir {
    PosX,
    NegX,
    PosZ,
    NegZ,
}

impl MoveDir {
    fn vec3(self) -> Vec3 {
        match self {
            MoveDir::PosX => Vec3::X,
            MoveDir::NegX => -Vec3::X,
            MoveDir::PosZ => Vec3::Z,
            MoveDir::NegZ => -Vec3::Z,
        }
    }
}

#[derive(Component)]
struct Bike {
    dir: MoveDir,
    speed: f32,
    health: f32,
    grinding: bool,
}

// Smoothed visual for player bike (render-only pose)
#[derive(Component)]
struct VisualBike;

#[derive(Component)]
struct FollowCam;

// Camera rig state to smooth the follow direction
#[derive(Component)]
struct CamRig {
    smoothed_yaw: f32,
}

#[derive(Bundle)]
struct WallBundle {
    pbr: PbrBundle,
    wall: Wall,
}

#[derive(Component, Clone)]
struct Wall {
    // axis-aligned rectangular prism wall segment
    // stored as center and half extents for simple point-box distance
    center: Vec3,
    half_extents: Vec3,
    depth_bias: f32, // represents how deep the originating grind was
}

#[derive(Resource, Default)]
struct TrailTimer(Timer);

#[derive(Resource)]
struct TrailAssets {
    cube: Handle<Mesh>,
    material: Handle<StandardMaterial>,
}

#[derive(Resource)]
struct ActiveTrail {
    entity: Entity,
    axis: Axis,
    start: Vec3,
}

#[derive(Component)]
struct TrailSegment;

fn main() {
    App::new()
        .insert_resource(ClearColor(Color::WHITE))
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Cathexis".into(),
                resolution: (1280.0, 720.0).into(),
                resizable: true,
                ..default()
            }),
            ..default()
        }))
        .insert_resource(AmbientLight {
            color: Color::rgb(0.92, 0.92, 0.92),
            brightness: 1.0,
        })
        .insert_resource(TrailTimer(Timer::from_seconds(0.01, TimerMode::Repeating)))
        .add_systems(Startup, setup)
        .add_systems(Update, (
            ui_health,
            movement_input,
            bike_movement,
            maintain_trail,
            camera_follow,
            update_bike_material,
            clear_walls_on_event,
        ))
        .run();
}

fn setup(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    // Load modern minimalist font
    let font: Handle<Font> = assets.load("fonts/InterVariable.ttf");
    // trail assets
    let trail_mesh = meshes.add(Mesh::from(shape::Box::new(1.0, TRAIL_HEIGHT, 1.0)));
    let trail_mat = materials.add(StandardMaterial {
        base_color: Color::rgba(0.0, 0.0, 0.0, 0.35),
        emissive: Color::rgba(0.0, 0.0, 0.0, 0.18),
        unlit: true,
        ..default()
    });
    commands.insert_resource(TrailAssets { cube: trail_mesh.clone(), material: trail_mat.clone() });

    // Light
    commands.spawn((DirectionalLightBundle {
        directional_light: DirectionalLight {
            illuminance: 12_000.0,
            shadows_enabled: false,
            ..default()
        },
        transform: Transform::from_xyz(40.0, 80.0, 40.0)
            .looking_at(Vec3::ZERO, Vec3::Y),
        ..default()
    },));

    // Minimalist ground (white world); we use a faint grid via PBR material tint
    let ground_mesh = meshes.add(Mesh::from(shape::Plane { size: ARENA_SIZE * 2.0, subdivisions: 0 }));
    let ground_mat = materials.add(StandardMaterial {
        base_color: Color::rgb(1.0, 1.0, 1.0),
        perceptual_roughness: 0.95,
        metallic: 0.0,
        ..default()
    });
    commands.spawn(PbrBundle {
        mesh: ground_mesh,
        material: ground_mat,
        transform: Transform::from_translation(Vec3::ZERO),
        ..default()
    });

    // Player bike
    let bike_color = Color::rgb(0.1, 0.1, 0.1);
    let bike_mesh = meshes.add(Mesh::from(shape::Box::new(BIKE_WIDTH, BIKE_HEIGHT, BIKE_LENGTH)));
    let bike_mat = materials.add(StandardMaterial {
        base_color: bike_color,
        emissive: Color::BLACK,
        metallic: 0.1,
        perceptual_roughness: 0.7,
        ..default()
    });
    let bike_entity = commands
        .spawn((
            PbrBundle {
                mesh: bike_mesh,
                material: bike_mat,
                transform: Transform::from_xyz(0.0, BIKE_HEIGHT * 0.5, 0.0),
                ..default()
            },
            Player,
            Bike {
                dir: MoveDir::PosZ,
                speed: DEFAULT_SPEED,
                health: HEALTH_MAX,
                grinding: false,
            },
            VisualBike,
        ))
        .id();

    // Camera
    let cam_offset = Vec3::new(0.0, 20.0, -28.0);
    let cam_look_ahead = Vec3::new(0.0, 2.0, 14.0);
    commands.spawn((
        Camera3dBundle {
            transform: Transform::from_translation(cam_offset)
                .looking_at(cam_look_ahead, Vec3::Y),
            ..default()
        },
        FollowCam,
        CamRig { smoothed_yaw: 0.0 },
        Target(bike_entity),
    ));

    // Simple UI
    commands.spawn(NodeBundle {
        style: Style {
            width: Val::Percent(100.0),
            position_type: PositionType::Absolute,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::FlexStart,
            ..default()
        },
        background_color: BackgroundColor(Color::NONE),
        ..default()
    }).with_children(|parent| {
        parent.spawn((
            TextBundle::from_sections([
                TextSection::new(
                    "CATHEXIS\n",
                    TextStyle { font: font.clone(), font_size: 34.0, color: Color::BLACK },
                ),
                TextSection::new(
                    "Health: ",
                    TextStyle { font: font.clone(), font_size: 18.0, color: Color::BLACK },
                ),
                TextSection::new(
                    "100",
                    TextStyle { font: font.clone(), font_size: 18.0, color: Color::BLACK },
                ),
            ]),
            HealthText,
        ));
    });
}

#[derive(Component)]
struct HealthText;

#[derive(Component)]
struct Target(Entity);

fn ui_health(mut q_text: Query<&mut Text, With<HealthText>>, q_bike: Query<&Bike, With<Player>>) {
    if let Ok(bike) = q_bike.get_single() {
        if let Ok(mut text) = q_text.get_single_mut() {
            text.sections[2].value = format!("{}", bike.health.round());
        }
    }
}

fn movement_input(
    kb: Res<Input<KeyCode>>,
    mut q_bike: Query<&mut Bike, With<Player>>,
) {
    if let Ok(mut bike) = q_bike.get_single_mut() {
        // allow left/right 90-degree turns via Arrow keys and Z/X (relative to current forward)
        let turn_left = kb.just_pressed(KeyCode::Left) || kb.just_pressed(KeyCode::Z);
        let turn_right = kb.just_pressed(KeyCode::Right) || kb.just_pressed(KeyCode::X);
        if turn_left {
            bike.dir = match bike.dir {
                MoveDir::PosZ => MoveDir::PosX,
                MoveDir::NegZ => MoveDir::NegX,
                MoveDir::PosX => MoveDir::NegZ,
                MoveDir::NegX => MoveDir::PosZ,
            };
        } else if turn_right {
            bike.dir = match bike.dir {
                MoveDir::PosZ => MoveDir::NegX,
                MoveDir::NegZ => MoveDir::PosX,
                MoveDir::PosX => MoveDir::PosZ,
                MoveDir::NegX => MoveDir::NegZ,
            };
        }
    }
}

fn bike_movement(
    time: Res<Time>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut q_bike: Query<(Entity, &mut Transform, &mut Bike), (With<Player>, With<VisualBike>)>,
    q_walls: Query<&Wall>,
) {
    let Ok((_, mut transform, mut bike)) = q_bike.get_single_mut() else { return; };
    let dt = time.delta_seconds();

    let move_dir = bike.dir.vec3();
    let move_vec = move_dir * bike.speed * dt;
    let mut next_pos = transform.translation + move_vec;

    // Rotate bike to face direction (Y-up world)
    let yaw = match bike.dir {
        MoveDir::PosZ => 0.0,
        MoveDir::NegZ => std::f32::consts::PI,
        MoveDir::PosX => std::f32::consts::FRAC_PI_2,
        MoveDir::NegX => -std::f32::consts::FRAC_PI_2,
    };
    transform.rotation = Quat::from_rotation_y(yaw);

    // Collision and wall proximity
    let mut nearest_dist = f32::INFINITY;
    let mut penetration_depth = 0.0_f32;
    let mut grinding_candidate = false;

    for wall in q_walls.iter() {
        // Compute signed distance from bike AABB center to wall AABB
        let bike_center = next_pos;
        let bike_half = Vec3::new(BIKE_WIDTH * 0.5, BIKE_HEIGHT * 0.5, BIKE_LENGTH * 0.5);
    let delta = (bike_center - wall.center).abs() - (wall.half_extents + bike_half);
    // Ignore Y axis for collision and proximity with walls; walls are effectively vertical towers.
    let delta = Vec3::new(delta.x, 0.0, delta.z);
        let unsigned_dist = Vec3::new(delta.x.max(0.0), delta.y.max(0.0), delta.z.max(0.0)).length();

        // Overlap counts as penetration if overlapping on X and Z (ignore Y)
        let overlap_x = (-delta.x).max(0.0);
        let overlap_z = (-delta.z).max(0.0);
        let is_penetrating = overlap_x > 0.0 && overlap_z > 0.0;
        // Use the smallest horizontal overlap as penetration depth
        let pen = if is_penetrating { overlap_x.min(overlap_z) } else { 0.0 };
        // Respect wall depth bias: must exceed to count as true penetration
        let effective_pen = if pen > wall.depth_bias { pen - wall.depth_bias } else { 0.0 };

        nearest_dist = nearest_dist.min(unsigned_dist);
        if effective_pen > 0.0 {
            penetration_depth = penetration_depth.max(effective_pen);
        }

        // close enough to count as near/grinding
        if unsigned_dist < NEAR_WALL_DIST {
            grinding_candidate = true;
        }
    }

    // Speed modulation based on proximity
    if grinding_candidate {
        bike.speed = (bike.speed + ACCEL_NEAR_WALL * dt)
            .min(DEFAULT_SPEED * MAX_SPEED_MULT_WHEN_GRINDING);
    } else {
        bike.speed = (bike.speed - DECEL_AWAY_WALL * dt).max(DEFAULT_SPEED);
    }

    // Health regen
    bike.health = (bike.health + HEALTH_REGEN_PER_S * dt).min(HEALTH_MAX);
    // Clamp to avoid negative underflow jitter
    if bike.health < 0.0 { bike.health = 0.0; }

    // Resolve collision: if penetrating, apply health loss proportional to depth and speed
    if penetration_depth > 0.002 {
        let impact_force = penetration_depth * bike.speed;
        let health_loss = impact_force * HEALTH_LOSS_COEFF * dt;
        let prev_health = bike.health;
        bike.health -= health_loss;

        // Grinding logic: if we have some health left, snap position to surface and slide along
        if bike.health > 0.0 {
            bike.grinding = true;
            // Slide: move back along movement vector to reduce penetration
            next_pos = transform.translation; // cancel forward advance for this frame
        } else {
            // Death: reset bike and request wall clear
            bike.health = HEALTH_MAX;
            bike.speed = DEFAULT_SPEED;
            bike.dir = MoveDir::PosZ;
            next_pos = Vec3::new(0.0, BIKE_HEIGHT * 0.5, 0.0);
            commands.spawn((ClearWallsEvent,));
        }

        // Temporarily skip spawning extra grind-depth markers at the bike position to avoid self-collision.
    } else {
        bike.grinding = false;
    }

    // Apply translation only if not penetrating; otherwise stay at current transform (already set).
    if penetration_depth <= 0.0 {
        transform.translation = next_pos;
    }
}

#[derive(Component)]
struct ClearWallsEvent;

#[derive(Component)]
struct Border;

fn _spawn_borders(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let wall_mat = materials.add(StandardMaterial {
        base_color: Color::rgba(0.0, 0.0, 0.0, 0.08),
        unlit: true,
        ..default()
    });
    let thickness = 1.0;
    let height = 4.0;
    let long = ARENA_SIZE * 2.0;
    let half = ARENA_SIZE;
    let mesh_x = meshes.add(Mesh::from(shape::Box::new(long, height, thickness)));
    let mesh_z = meshes.add(Mesh::from(shape::Box::new(thickness, height, long)));
    // +Z
    commands.spawn((PbrBundle {
        mesh: mesh_x.clone(),
        material: wall_mat.clone(),
        transform: Transform::from_xyz(0.0, height * 0.5, half),
        ..default()
    }, Border));
    // -Z
    commands.spawn((PbrBundle {
        mesh: mesh_x,
        material: wall_mat.clone(),
        transform: Transform::from_xyz(0.0, height * 0.5, -half),
        ..default()
    }, Border));
    // +X
    commands.spawn((PbrBundle {
        mesh: mesh_z.clone(),
        material: wall_mat.clone(),
        transform: Transform::from_xyz(half, height * 0.5, 0.0),
        ..default()
    }, Border));
    // -X
    commands.spawn((PbrBundle {
        mesh: mesh_z,
        material: wall_mat,
        transform: Transform::from_xyz(-half, height * 0.5, 0.0),
        ..default()
    }, Border));
}

fn maintain_trail(
    time: Res<Time>,
    mut timer: ResMut<TrailTimer>,
    mut commands: Commands,
    trail_assets: Res<TrailAssets>,
    mut active: Local<Option<ActiveTrail>>,
    q_bike: Query<(&Transform, &Bike), With<Player>>,
    q_existing: Query<Entity, With<TrailSegment>>,
) {
    timer.0.tick(time.delta());
    if !timer.0.just_finished() { return; }

    let Ok((transform, bike)) = q_bike.get_single() else { return; };
    let axis = match bike.dir { MoveDir::PosX | MoveDir::NegX => Axis::X, _ => Axis::Z };

    let start_new = match *active {
        None => true,
        Some(ActiveTrail { axis: a, entity, .. }) => {
            // Check if entity still exists
            if q_existing.get(entity).is_err() {
                true // entity was despawned, start new
            } else {
                a != axis // axis changed, start new
            }
        }
    };

    if start_new {
        // start new trail at current position (for visual continuity)
        let mut start = transform.translation;
        start.y = TRAIL_HEIGHT * 0.5;
        let entity = commands.spawn((
            PbrBundle {
                mesh: trail_assets.cube.clone(),
                material: trail_assets.material.clone(),
                transform: Transform::from_translation(start).with_scale(Vec3::new(TRAIL_THICKNESS, 1.0, TRAIL_THICKNESS)),
                ..default()
            },
            TrailSegment,
        )).id();
        *active = Some(ActiveTrail { entity, axis, start });
    }

    if let Some(ActiveTrail { entity, axis, start }) = *active {
        // Check entity still exists before trying to update it
        if q_existing.get(entity).is_err() {
            *active = None;
            return;
        }
        
        let mut end = transform.translation;
        end.y = TRAIL_HEIGHT * 0.5;
        // shorten active segment so it doesn't reach under the bike to avoid self-collision
        let forward = match axis { 
            Axis::X => Vec3::X * (if end.x >= start.x { 1.0 } else { -1.0 }), 
            Axis::Z => Vec3::Z * (if end.z >= start.z { 1.0 } else { -1.0 }) 
        };
        let safe_gap = BIKE_LENGTH * 0.8 + TRAIL_THICKNESS * 1.5;
        let end_eff = end - forward * safe_gap;
        let delta = end_eff - start;
        let (length, center, scale) = match axis {
            Axis::X => {
                let len = delta.x.abs().max(0.001);
                let center = Vec3::new((start.x + end_eff.x) * 0.5, TRAIL_HEIGHT * 0.5, start.z);
                (len, center, Vec3::new(len, 1.0, TRAIL_THICKNESS))
            }
            Axis::Z => {
                let len = delta.z.abs().max(0.001);
                let center = Vec3::new(start.x, TRAIL_HEIGHT * 0.5, (start.z + end_eff.z) * 0.5);
                (len, center, Vec3::new(TRAIL_THICKNESS, 1.0, len))
            }
        };
        
        if let Some(mut entity_commands) = commands.get_entity(entity) {
            entity_commands.insert(Transform::from_translation(center).with_scale(scale));
            // Only add collision for long segments
            if length >= MIN_COLLIDABLE_LENGTH {
                let half_extents = match axis {
                    Axis::X => Vec3::new(length * 0.5, TRAIL_HEIGHT * 0.5, TRAIL_THICKNESS * 0.5),
                    Axis::Z => Vec3::new(TRAIL_THICKNESS * 0.5, TRAIL_HEIGHT * 0.5, length * 0.5),
                };
                entity_commands.insert(Wall { center, half_extents, depth_bias: 0.0 });
            }
        }
    }
}

fn camera_follow(
    time: Res<Time>,
    mut q_cam: Query<(&mut Transform, &mut CamRig, &Target), (With<FollowCam>, Without<Player>)>,
    q_bike: Query<(&Transform, &Bike), (With<Player>, With<VisualBike>, Without<FollowCam>)>,
) {
    let Ok((mut cam_tx, mut rig, target)) = q_cam.get_single_mut() else { return; };
    let Ok((bike_tx, bike)) = q_bike.get(target.0) else { return; };

    // Get the desired yaw from bike direction
    let desired_yaw = match bike.dir {
        MoveDir::PosZ => 0.0,
        MoveDir::NegZ => std::f32::consts::PI,
        MoveDir::PosX => std::f32::consts::FRAC_PI_2,
        MoveDir::NegX => -std::f32::consts::FRAC_PI_2,
    };
    
    // Calculate shortest angle difference
    let mut delta_yaw = desired_yaw - rig.smoothed_yaw;
    // Wrap to [-PI, PI] for shortest rotation
    while delta_yaw > std::f32::consts::PI {
        delta_yaw -= 2.0 * std::f32::consts::PI;
    }
    while delta_yaw < -std::f32::consts::PI {
        delta_yaw += 2.0 * std::f32::consts::PI;
    }

    // Insanely fast but smooth yaw rotation
    let cam_rot_lerp = 1.0 - (0.005_f32).powf(time.delta_seconds()); // insanely fast rotation
    rig.smoothed_yaw += delta_yaw * cam_rot_lerp;
    
    // Normalize yaw to [0, 2PI]
    while rig.smoothed_yaw < 0.0 {
        rig.smoothed_yaw += 2.0 * std::f32::consts::PI;
    }
    while rig.smoothed_yaw >= 2.0 * std::f32::consts::PI {
        rig.smoothed_yaw -= 2.0 * std::f32::consts::PI;
    }

    // Calculate camera position based on smoothed yaw
    let smoothed_forward = Vec3::new(rig.smoothed_yaw.sin(), 0.0, rig.smoothed_yaw.cos());
    let distance = 28.0;
    let height = 20.0;
    let desired_pos = bike_tx.translation - smoothed_forward * distance + Vec3::Y * height;
    
    // Insanely fast position following
    let cam_pos_lerp = 1.0 - (0.003_f32).powf(time.delta_seconds()); // insanely fast following
    cam_tx.translation = cam_tx.translation.lerp(desired_pos, cam_pos_lerp);

    // Look at the bike with a slight forward offset
    let look_target = bike_tx.translation + smoothed_forward * 5.0 + Vec3::Y * 2.0;
    cam_tx.look_at(look_target, Vec3::Y);
}

fn update_bike_material(
    mut q: Query<(&Bike, &mut Handle<StandardMaterial>, &mut Transform), With<Player>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if let Ok((bike, mut mat_handle, mut _tx)) = q.get_single_mut() {
        if let Some(mat) = materials.get_mut(&*mat_handle) {
            // Subtle emissive when grinding and speed tint
            let speed_t = (bike.speed - DEFAULT_SPEED) / (DEFAULT_SPEED * (MAX_SPEED_MULT_WHEN_GRINDING - 1.0));
            let speed_t = speed_t.clamp(0.0, 1.0);
            mat.emissive = Color::rgba(0.0, 0.0, 0.0, 0.15 + 0.25 * speed_t);
            mat.base_color = Color::rgb(0.08, 0.08, 0.08);
        }
    }
}

fn clear_walls_on_event(
    mut commands: Commands,
    q_event: Query<Entity, With<ClearWallsEvent>>,
    q_trail_segments: Query<Entity, With<TrailSegment>>,
    mut active: Local<Option<ActiveTrail>>,
) {
    let mut any = false;
    for e in q_event.iter() {
        commands.entity(e).despawn();
        any = true;
    }
    if !any { return; }
    
    // Clear active trail reference
    *active = None;
    
    // Despawn all trail segments
    for e in q_trail_segments.iter() {
        commands.entity(e).despawn_recursive();
    }
}


