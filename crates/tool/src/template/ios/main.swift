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
        else { return print("\(plugin): 返事を JSON にできません") }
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

_ = Engine.plugins
engine_set_handler { plugin, payload in
    guard let plugin, let payload else { return }
    let name = String(cString: plugin)
    let value = try? JSONSerialization.jsonObject(with: Data(String(cString: payload).utf8))
    guard let target = Engine.plugins[name] else {
        return print("\(name) というプラグインはありません")
    }
    target.call(value as? [String: Any] ?? [:])
}
game_main()
