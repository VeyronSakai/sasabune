//! 2D と 3D の物理。内部の状態もすべて `World` に置くので、巻き戻しと再生がそのまま使える。
//!
//! ゲームの `register` で `d2::register` か `d3::register` を、`systems` で `d2::system()` か
//! `d3::system()` を呼ぶ。

macro_rules! dimension {
    ($rapier:ident, $body:literal, $collider:literal, $state:literal) => {
        use std::collections::BTreeMap;

        use engine::glam::{Quat, Vec3};
        use engine::schemars::{self, JsonSchema};
        use engine::serde::{Deserialize, Serialize};
        use engine::{Component, Entity, Registry, Resource, System, TICKS_PER_SECOND, World};
        use $rapier::prelude::{
            BroadPhaseBvh, CCDSolver, ColliderBuilder, ColliderHandle, ColliderSet,
            ImpulseJointSet, IntegrationParameters, IslandManager, MultibodyJointSet, NarrowPhase,
            PhysicsPipeline, Pose, QueryFilter, Ray, RigidBodyBuilder, RigidBodyHandle,
            RigidBodySet, SoftBodySet,
        };

        /// 動く物体。付けなければ、`Collider` は動かない壁になる。
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(crate = "engine::serde")]
        pub struct Body {
            pub kind: BodyKind,
            /// 1 秒あたりのメートル。毎回、物理の結果が書き戻される。
            #[serde(default)]
            pub velocity: Vector,
            /// 1 秒あたりのラジアン。毎回、物理の結果が書き戻される。
            #[serde(default)]
            pub spin: Spin,
            #[serde(default)]
            pub lock_rotation: bool,
            #[serde(default = "one")]
            pub gravity_scale: f32,
        }

        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
        #[serde(crate = "engine::serde", rename_all = "snake_case")]
        pub enum BodyKind {
            /// 重力や衝突で動く。
            Dynamic,
            /// `velocity` のとおりに動き、押されない。動く床などに使う。
            Kinematic,
        }

        /// 当たり判定。
        #[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(crate = "engine::serde")]
        pub struct Collider {
            pub shape: ColliderShape,
            /// 通り抜けられるが、重なりは分かる。
            #[serde(default)]
            pub sensor: bool,
            #[serde(default = "half")]
            pub friction: f32,
            /// 跳ね返りの強さ。0 から 1。
            #[serde(default)]
            pub bounce: f32,
            #[serde(default = "one")]
            pub density: f32,
        }

        #[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(crate = "engine::serde", rename_all = "snake_case")]
        pub enum ColliderShape {
            /// 各辺の長さ。
            Box(Vector),
            /// 半径。
            Ball(f32),
            /// Y 方向に伸びたカプセル。`height` は両端の丸い部分を含む。
            Capsule { height: f32, radius: f32 },
        }

        impl Component for Body {
            const NAME: &'static str = $body;
        }

        impl Component for Collider {
            const NAME: &'static str = $collider;
        }

        fn one() -> f32 {
            1.0
        }

        fn half() -> f32 {
            0.5
        }

        /// 重なっている相手。
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Touch {
            pub other: Entity,
            /// 相手から自分へ向かう向き。センサーとの重なりでは 0 になる。
            pub normal: Vector,
        }

        #[derive(Clone, Serialize)]
        #[serde(crate = "engine::serde")]
        struct Link {
            body: RigidBodyHandle,
            collider: ColliderHandle,
            kind: Option<BodyKind>,
            source: Collider,
            scale: Vec3,
            pose: Pose,
        }

        #[derive(Clone, Default, Serialize)]
        #[serde(crate = "engine::serde")]
        struct Physics {
            links: BTreeMap<Entity, Link>,
            islands: IslandManager,
            broad_phase: BroadPhaseBvh,
            narrow_phase: NarrowPhase,
            bodies: RigidBodySet,
            colliders: ColliderSet,
            joints: ImpulseJointSet,
            multibody_joints: MultibodyJointSet,
            soft_bodies: SoftBodySet,
        }

        impl Resource for Physics {
            const NAME: &'static str = $state;
        }

        pub fn register(registry: &mut Registry) {
            registry.component::<Body>().component::<Collider>();
        }

        /// 物理を 1 回進める。速度を決める処理の後、結果を見る処理の前に置く。
        pub fn system<I>() -> System<I> {
            System { name: $state, run: |world, _| step(world) }
        }

        fn step(world: &mut World) {
            let mut physics = world.take_resource::<Physics>().unwrap_or_default();
            physics.read(world);
            physics.advance();
            physics.write(world);
            world.insert_resource(physics);
        }

        impl Physics {
            /// ゲームの状態を物理に写す。
            fn read(&mut self, world: &World) {
                let gone: Vec<Entity> = self
                    .links
                    .iter()
                    .filter(|(entity, link)| {
                        world.get::<Collider>(**entity) != Some(&link.source)
                            || world.get::<Body>(**entity).map(|body| body.kind) != link.kind
                            || world.world_matrix(**entity).is_some_and(|matrix| {
                                !matrix
                                    .to_scale_rotation_translation()
                                    .0
                                    .abs_diff_eq(link.scale, 1e-3)
                            })
                    })
                    .map(|(entity, _)| *entity)
                    .collect();
                for entity in gone {
                    if let Some(link) = self.links.remove(&entity) {
                        self.bodies.remove(
                            link.body,
                            &mut self.islands,
                            &mut self.colliders,
                            &mut self.joints,
                            &mut self.multibody_joints,
                            &mut self.soft_bodies,
                            true,
                        );
                    }
                }
                for (entity, collider) in world.query::<Collider>() {
                    let Some(matrix) = world.world_matrix(entity) else { continue };
                    let (scale, rotation, position) = matrix.to_scale_rotation_translation();
                    let pose = to_pose(position, rotation);
                    let body = world.get::<Body>(entity);
                    let link = self.links.entry(entity).or_insert_with(|| {
                        let builder = match body.map(|body| body.kind) {
                            Some(BodyKind::Dynamic) => {
                                RigidBodyBuilder::dynamic().ccd_enabled(true)
                            }
                            Some(BodyKind::Kinematic) => {
                                RigidBodyBuilder::kinematic_velocity_based()
                            }
                            None => RigidBodyBuilder::fixed(),
                        };
                        let handle = self.bodies.insert(builder.pose(pose));
                        let shape = build(collider, scale).user_data(entity.to_bits().into());
                        let collider_handle =
                            self.colliders.insert_with_parent(shape, handle, &mut self.bodies);
                        Link {
                            body: handle,
                            collider: collider_handle,
                            kind: body.map(|body| body.kind),
                            source: collider.clone(),
                            scale,
                            pose,
                        }
                    });
                    let rigid = &mut self.bodies[link.body];
                    if pose != link.pose {
                        rigid.set_position(pose, true);
                        link.pose = pose;
                    }
                    if let Some(body) = body {
                        if from_vector(rigid.linvel()) != body.velocity {
                            rigid.set_linvel(body.velocity.into(), true);
                        }
                        if from_spin(rigid.angvel()) != body.spin {
                            rigid.set_angvel(body.spin.into(), true);
                        }
                        if rigid.is_rotation_locked() != locks(body.lock_rotation) {
                            rigid.lock_rotations(body.lock_rotation, true);
                        }
                        if rigid.gravity_scale() != body.gravity_scale {
                            rigid.set_gravity_scale(body.gravity_scale, true);
                        }
                    }
                }
            }

            fn advance(&mut self) {
                let parameters = IntegrationParameters {
                    dt: 1.0 / TICKS_PER_SECOND as f32,
                    ..IntegrationParameters::default()
                };
                PhysicsPipeline::new().step(
                    gravity(),
                    &parameters,
                    &mut self.islands,
                    &mut self.broad_phase,
                    &mut self.narrow_phase,
                    &mut self.bodies,
                    &mut self.colliders,
                    &mut self.joints,
                    &mut self.multibody_joints,
                    &mut self.soft_bodies,
                    &mut CCDSolver::new(),
                    &(),
                    &(),
                );
            }

            /// 物理の結果をゲームの状態に写す。
            fn write(&mut self, world: &mut World) {
                for (&entity, link) in &mut self.links {
                    let Some(kind) = link.kind else { continue };
                    let rigid = &self.bodies[link.body];
                    let pose = *rigid.position();
                    if pose != link.pose {
                        let parent =
                            world.parent(entity).and_then(|parent| world.world_matrix(parent));
                        let at = world
                            .world_matrix(entity)
                            .unwrap_or_default()
                            .transform_point3(Vec3::ZERO);
                        let (mut position, mut rotation) = from_pose(&pose, at);
                        if let Some(parent) = parent.filter(|m| *m != engine::glam::Mat4::IDENTITY)
                        {
                            let (_, parent_rotation, _) = parent.to_scale_rotation_translation();
                            position = parent.inverse().transform_point3(position);
                            rotation = parent_rotation.inverse() * rotation;
                        }
                        if let Some(transform) = world.transform_mut(entity) {
                            transform.position = position;
                            transform.rotation = rotation;
                        }
                        // 行列を経由した誤差で、次の回に「ゲームが動かした」と見なさないようにする。
                        if let Some(matrix) = world.world_matrix(entity) {
                            let (_, rotation, position) = matrix.to_scale_rotation_translation();
                            link.pose = to_pose(position, rotation);
                        }
                    }
                    if kind == BodyKind::Dynamic
                        && let Some(body) = world.get_mut::<Body>(entity)
                    {
                        body.velocity = from_vector(rigid.linvel());
                        body.spin = from_spin(rigid.angvel());
                    }
                }
            }
        }

        /// 最後に物理を進めた時点で、`entity` に触れているもの。
        pub fn touches(world: &World, entity: Entity) -> Vec<Touch> {
            let Some(physics) = world.resource::<Physics>() else { return Vec::new() };
            let Some(link) = physics.links.get(&entity) else { return Vec::new() };
            let owner = |handle: ColliderHandle| {
                physics.colliders.get(handle).map(|c| Entity::from_bits(c.user_data as u64))
            };
            let mut touches = Vec::new();
            for pair in physics.narrow_phase.contact_pairs_with(link.collider) {
                let first = pair.collider1 == link.collider;
                let other = if first { pair.collider2 } else { pair.collider1 };
                let manifold = pair.manifolds().iter().find(|m| !m.data.solver_contacts.is_empty());
                if let (Some(other), Some(manifold)) = (owner(other), manifold) {
                    let normal = if first { -manifold.data.normal } else { manifold.data.normal };
                    touches.push(Touch { other, normal: from_vector(normal) });
                }
            }
            for (a, b, intersecting) in physics.narrow_phase.intersection_pairs_with(link.collider)
            {
                let other = if a == link.collider { b } else { a };
                if let Some(other) = owner(other).filter(|_| intersecting) {
                    touches.push(Touch { other, normal: Vector::default() });
                }
            }
            touches.retain(|touch| world.contains(touch.other));
            touches.sort_by_key(|touch| touch.other);
            touches
        }

        /// 下から支えられているか。坂は 45 度まで足場とみなす。跳んで離れていくときは含まない。
        pub fn grounded(world: &World, entity: Entity) -> bool {
            let Some(physics) = world.resource::<Physics>() else { return false };
            let velocity = |entity| {
                let link = physics.links.get(&entity);
                link.map_or_else(Default::default, |link| physics.bodies[link.body].linvel())
            };
            let own: $rapier::math::Vector = velocity(entity);
            touches(world, entity).iter().any(|touch| {
                let normal: $rapier::math::Vector = touch.normal.into();
                touch.normal[1] > 0.7 && (own - velocity(touch.other)).dot(normal) < 0.5
            })
        }

        /// `from` から `direction` へ伸ばした線が最初に当たるものと、そこまでの距離。センサーは通り抜ける。
        pub fn raycast(
            world: &World,
            from: Vector,
            direction: Vector,
            distance: f32,
            ignore: Option<Entity>,
        ) -> Option<(Entity, f32)> {
            let physics = world.resource::<Physics>()?;
            let mut filter = QueryFilter::default().exclude_sensors();
            filter.exclude_collider =
                ignore.and_then(|entity| physics.links.get(&entity)).map(|link| link.collider);
            let pipeline = physics.broad_phase.as_query_pipeline(
                physics.narrow_phase.query_dispatcher(),
                &physics.bodies,
                &physics.colliders,
                filter,
            );
            let direction: $rapier::math::Vector = direction.into();
            let ray = Ray::new(from.into(), direction.normalize_or_zero());
            let (handle, distance) = pipeline.cast_ray(&ray, distance, true)?;
            Some((Entity::from_bits(physics.colliders.get(handle)?.user_data as u64), distance))
        }
    };
}

pub mod d2 {
    dimension!(rapier2d, "Body2d", "Collider2d", "physics_2d");

    pub type Vector = [f32; 2];
    pub type Spin = f32;

    fn gravity() -> rapier2d::math::Vector {
        rapier2d::math::Vector::new(0.0, -9.81)
    }

    fn build(collider: &Collider, scale: Vec3) -> ColliderBuilder {
        let radius_scale = scale.x.abs().max(scale.y.abs());
        match collider.shape {
            ColliderShape::Box([x, y]) => {
                ColliderBuilder::cuboid(x * scale.x.abs() / 2.0, y * scale.y.abs() / 2.0)
            }
            ColliderShape::Ball(radius) => ColliderBuilder::ball(radius * radius_scale),
            ColliderShape::Capsule { height, radius } => ColliderBuilder::capsule_y(
                (height / 2.0 - radius).max(0.0) * scale.y.abs(),
                radius * scale.x.abs(),
            ),
        }
        .sensor(collider.sensor)
        .friction(collider.friction)
        .restitution(collider.bounce)
        .density(collider.density)
    }

    fn to_pose(position: Vec3, rotation: Quat) -> Pose {
        let right = rotation * Vec3::X;
        Pose::new(position.truncate(), engine::libm::atan2f(right.y, right.x))
    }

    fn from_pose(pose: &Pose, old_position: Vec3) -> (Vec3, Quat) {
        let position = pose.translation.extend(old_position.z);
        (position, Quat::from_rotation_z(pose.rotation.angle()))
    }

    fn from_vector(vector: rapier2d::math::Vector) -> Vector {
        vector.into()
    }

    fn from_spin(spin: f32) -> Spin {
        spin
    }

    fn locks(lock: bool) -> bool {
        lock
    }
}

pub mod d3 {
    dimension!(rapier3d, "Body3d", "Collider3d", "physics_3d");

    pub type Vector = [f32; 3];
    pub type Spin = [f32; 3];

    fn gravity() -> rapier3d::math::Vector {
        rapier3d::math::Vector::new(0.0, -9.81, 0.0)
    }

    fn build(collider: &Collider, scale: Vec3) -> ColliderBuilder {
        let scale = scale.abs();
        match collider.shape {
            ColliderShape::Box([x, y, z]) => {
                ColliderBuilder::cuboid(x * scale.x / 2.0, y * scale.y / 2.0, z * scale.z / 2.0)
            }
            ColliderShape::Ball(radius) => ColliderBuilder::ball(radius * scale.max_element()),
            ColliderShape::Capsule { height, radius } => ColliderBuilder::capsule_y(
                (height / 2.0 - radius).max(0.0) * scale.y,
                radius * scale.x.max(scale.z),
            ),
        }
        .sensor(collider.sensor)
        .friction(collider.friction)
        .restitution(collider.bounce)
        .density(collider.density)
    }

    fn to_pose(position: Vec3, rotation: Quat) -> Pose {
        Pose::from_parts(position, rotation)
    }

    fn from_pose(pose: &Pose, _: Vec3) -> (Vec3, Quat) {
        (pose.translation, pose.rotation)
    }

    fn from_vector(vector: rapier3d::math::Vector) -> Vector {
        vector.into()
    }

    fn from_spin(spin: rapier3d::math::AngVector) -> Spin {
        spin.into()
    }

    fn locks(lock: bool) -> [bool; 3] {
        [lock; 3]
    }
}
