import Observation
import OSLog
import UserNotifications

protocol NotificationScheduling: Sendable {
    func requestPermission() async throws -> Bool
    func schedule(_ request: sending UNNotificationRequest) async throws
}

extension UNUserNotificationCenter: NotificationScheduling {
    func requestPermission() async throws -> Bool {
        try await requestAuthorization(options: [.alert, .sound])
    }

    func schedule(_ request: sending UNNotificationRequest) async throws {
        try await add(request)
    }
}

@MainActor
@Observable
final class TimerController {
    private(set) var isPermissionDenied = false

    private let scheduler: any NotificationScheduling
    private let logger = Logger(subsystem: "com.enekoiza.enitimer", category: "timer")

    init(scheduler: any NotificationScheduling) {
        self.scheduler = scheduler
    }

    func start() async {
        do {
            let isGranted = try await scheduler.requestPermission()
            isPermissionDenied = !isGranted
            guard isGranted else { return }
            try await scheduler.schedule(TimerNotification.request())
        } catch {
            logger.error("Could not start the timer: \(error.localizedDescription)")
        }
    }

    func handle(actionIdentifier: String) async {
        guard actionIdentifier == TimerNotification.repeatActionIdentifier else { return }
        await start()
    }
}
