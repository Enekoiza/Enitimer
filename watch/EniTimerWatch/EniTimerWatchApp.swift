import SwiftUI

@main
struct EniTimerWatchApp: App {
    @WKApplicationDelegateAdaptor private var appDelegate: AppDelegate

    var body: some Scene {
        WindowGroup {
            ContentView(controller: appDelegate.controller)
        }
    }
}
