import UIKit

/// Calls a native SDK. Place it in `plugins/<name>/ios`.
protocol EnginePlugin: AnyObject {
    init()
    /// Receives requests the game sent with `World::call_native`. Called on the main thread.
    func call(_ payload: [String: Any])
}

enum Engine {
    static let plugins: [String: EnginePlugin] = makePlugins()

    /// Delivers a reply to the game. May be called from any thread.
    static func reply(_ plugin: String, _ payload: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: payload),
            let text = String(data: data, encoding: .utf8)
        else { return print("\(plugin): cannot turn the reply into JSON") }
        engine_deliver(plugin, text)
    }

    /// The screen on top of which ads and the like are shown.
    static var viewController: UIViewController? {
        let windows = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }.flatMap(\.windows)
        return (windows.first(where: \.isKeyWindow) ?? windows.first ?? UIApplication.shared.windows.first)?
            .rootViewController
    }
}

/// Moves the window created by winit 0.30 into the scene. A window outside a scene is not shown.
enum SceneWindows {
    private static var waiting: [UIWindow] = []
    private static var observers: [NSObjectProtocol] = []

    /// Call this before `game_main`. winit creates its window before the scene connects.
    static func start() {
        let center = NotificationCenter.default
        observers = [
            center.addObserver(forName: UIWindow.didBecomeVisibleNotification, object: nil, queue: nil) {
                guard let window = $0.object as? UIWindow, window.windowScene == nil else { return }
                waiting.append(window)
                attach()
            },
            center.addObserver(forName: UIScene.willConnectNotification, object: nil, queue: nil) { _ in
                attach()
            },
        ]
    }

    private static func attach() {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let scene = scenes.first(where: { $0.session.role == .windowApplication }) else { return }
        let windows = waiting
        waiting = []
        for window in windows {
            // Set the scene before the controller, or landscape games may keep a portrait safe area.
            let controller = window.rootViewController
            window.rootViewController = nil
            window.windowScene = scene
            window.frame = scene.coordinateSpace.bounds
            window.rootViewController = controller
            window.makeKeyAndVisible()
        }
    }
}

SceneWindows.start()
_ = Engine.plugins
engine_set_handler { plugin, payload in
    guard let plugin, let payload else { return }
    let name = String(cString: plugin)
    let value = try? JSONSerialization.jsonObject(with: Data(String(cString: payload).utf8))
    guard let target = Engine.plugins[name] else {
        return print("There is no plugin \(name)")
    }
    target.call(value as? [String: Any] ?? [:])
}
game_main()
