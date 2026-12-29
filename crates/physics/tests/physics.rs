//! The expected hashes were generated on macOS (arm64). If this passes elsewhere, even the physics
//! calculations match.

use engine::glam::{Quat, Vec3};
use engine::{Component, Entity, System, Transform, World};

fn spawn<T: Component>(world: &mut World, position: Vec3, component: T) -> Entity {
    let transform = Transform { position, ..Default::default() };
    let entity = world.spawn("E", None, transform).unwrap();
    world.insert(entity, component);
    entity
}

fn steps(world: &mut World, system: &System<()>, count: usize) {
    (0..count).for_each(|_| (system.run)(world, &()));
}

fn y(world: &World, entity: Entity) -> f32 {
    world.transform(entity).unwrap().position.y
}

mod d2 {
    use physics::d2::*;

    use super::*;

    fn collider(shape: ColliderShape) -> Collider {
        Collider { shape, sensor: false, friction: 0.5, bounce: 0.0, density: 1.0 }
    }

    fn body() -> Body {
        Body {
            kind: BodyKind::Dynamic,
            velocity: [0.0; 2],
            spin: 0.0,
            lock_rotation: false,
            gravity_scale: 1.0,
        }
    }

    fn scene() -> (World, Entity, Entity) {
        let mut world = World::new(0);
        let floor = collider(ColliderShape::Box([10.0, 1.0]));
        let floor = spawn(&mut world, Vec3::new(0.0, -0.5, 0.0), floor);
        let ball = spawn(&mut world, Vec3::new(0.0, 3.0, 5.0), collider(ColliderShape::Ball(0.5)));
        world.insert(ball, body());
        (world, floor, ball)
    }

    #[test]
    fn 落ちて床に乗る() {
        let (mut world, floor, ball) = scene();
        steps(&mut world, &system(), 1);
        assert!(!grounded(&world, ball));
        steps(&mut world, &system(), 180);
        assert!((y(&world, ball) - 0.5).abs() < 0.02, "{}", y(&world, ball));
        assert_eq!(world.transform(ball).unwrap().position.z, 5.0, "奥行きは変えない");
        assert!(grounded(&world, ball));
        assert_eq!(touches(&world, ball)[0].other, floor);
        let (hit, distance) = raycast(&world, [3.0, 2.0], [0.0, -1.0], 10.0, None).unwrap();
        assert_eq!(hit, floor);
        assert!((distance - 2.0).abs() < 1e-3);

        // Right after jumping, it does not count as grounded even if some overlap remains.
        world.get_mut::<Body>(ball).unwrap().velocity = [0.0, 11.0];
        steps(&mut world, &system(), 1);
        assert!(!grounded(&world, ball));
    }

    #[test]
    fn ゲームからの移動と速度と削除が伝わる() {
        let (mut world, floor, ball) = scene();
        steps(&mut world, &system(), 120);
        world.transform_mut(ball).unwrap().position = Vec3::new(2.0, 4.0, 0.0);
        world.get_mut::<Body>(ball).unwrap().velocity = [1.0, 0.0];
        steps(&mut world, &system(), 30);
        let position = world.transform(ball).unwrap().position;
        assert!((position.x - 2.5).abs() < 0.05 && position.y < 4.0, "{position}");
        world.despawn(floor);
        steps(&mut world, &system(), 180);
        assert!(y(&world, ball) < -5.0);
    }

    #[test]
    fn センサーは通り抜けて重なりだけ分かる() {
        let (mut world, _, ball) = scene();
        let mut area = collider(ColliderShape::Box([4.0, 1.0]));
        area.sensor = true;
        let area = spawn(&mut world, Vec3::new(0.0, 0.5, 0.0), area);
        steps(&mut world, &system(), 180);
        assert!((y(&world, ball) - 0.5).abs() < 0.02);
        assert!(touches(&world, area).iter().any(|touch| touch.other == ball));
    }

    #[test]
    fn 複製して進めても_どの環境でも同じになる() {
        let (mut world, _, _) = scene();
        for i in 0..12 {
            let position = Vec3::new((i % 4) as f32 * 0.4 - 0.7, 2.0 + i as f32 * 0.6, 0.0);
            let entity = spawn(&mut world, position, collider(ColliderShape::Box([0.5, 0.5])));
            world.insert(entity, body());
        }
        steps(&mut world, &system(), 60);
        let mut copy = world.clone();
        steps(&mut world, &system(), 120);
        steps(&mut copy, &system(), 120);
        assert_eq!(world.hash(), copy.hash());
        assert_eq!(world.hash().to_string(), "ba9952dcdb47284c83017bfbe4d01ca9");
    }
}

mod d3 {
    use physics::d3::*;

    use super::*;

    #[test]
    fn 積んだ箱が崩れても_どの環境でも同じになる() {
        let mut world = World::new(0);
        let collider =
            |shape| Collider { shape, sensor: false, friction: 0.5, bounce: 0.1, density: 1.0 };
        let floor = collider(ColliderShape::Box([20.0, 1.0, 20.0]));
        spawn(&mut world, Vec3::new(0.0, -0.5, 0.0), floor);
        let mut top = None;
        for i in 0..10 {
            let position = Vec3::new(i as f32 * 0.13, 1.0 + i as f32 * 1.1, (i % 3) as f32 * 0.2);
            let shape = match i % 3 {
                0 => ColliderShape::Ball(0.5),
                1 => ColliderShape::Box([1.0, 1.0, 1.0]),
                _ => ColliderShape::Capsule { height: 1.2, radius: 0.3 },
            };
            let entity = spawn(&mut world, position, collider(shape));
            world.transform_mut(entity).unwrap().rotation = Quat::from_rotation_x(i as f32);
            world.insert(
                entity,
                Body {
                    kind: BodyKind::Dynamic,
                    velocity: [0.0; 3],
                    spin: [0.0; 3],
                    lock_rotation: false,
                    gravity_scale: 1.0,
                },
            );
            top = Some(entity);
        }
        steps(&mut world, &system(), 90);
        let mut copy = world.clone();
        steps(&mut world, &system(), 150);
        steps(&mut copy, &system(), 150);
        assert!(y(&world, top.unwrap()) > 0.0 && y(&world, top.unwrap()) < 5.0);
        assert_eq!(world.hash(), copy.hash());
        assert_eq!(world.hash().to_string(), "c346ddb2a9655abe894d50d50731793a");
    }
}
