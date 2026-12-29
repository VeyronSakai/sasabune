import UIKit

/// ネイティブの SDK を呼ぶもの。`plugins/<名前>/ios` に置く。
protocol EnginePlugin: AnyObject {
    init()
    /// ゲームが `World::call_native` で送った要求を受け取る。メインスレッドで呼ばれる。
    func call(_ payload: [String: Any])
}

enum Engine {
    static let plugins: [String: EnginePlugin] = makePlugins()

    /// ゲームに返事を届ける。どのスレッドから呼んでもよい。
    static func reply(_ plugin: String, _ payload: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: payload),
            let text = String(data: data, encoding: .utf8)
        else { return print("\(plugin): 返事を JSON にできません") }
        engine_deliver(plugin, text)
    }

    /// 広告などを上に出すための画面。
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
