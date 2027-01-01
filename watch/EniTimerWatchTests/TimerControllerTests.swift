import Testing
import UserNotifications

@testable import EniTimerWatch

@MainActor
struct TimerControllerTests {
    private let scheduler = SchedulerSpy()

    @Test func startSchedulesTheNotification() async {
        let controller = TimerController(scheduler: scheduler)

        await controller.start()

        #expect(scheduler.scheduled == [TimerNotification.requestIdentifier])
        #expect(!controller.isPermissionDenied)
    }

    @Test func startWithoutPermissionSchedulesNothing() async {
        scheduler.isGranted = false
        let controller = TimerController(scheduler: scheduler)

        await controller.start()

        #expect(scheduler.scheduled.isEmpty)
        #expect(controller.isPermissionDenied)
    }

    @Test func repeatActionSchedulesTheSameDuration() async {
        let controller = TimerController(scheduler: scheduler)

        await controller.handle(actionIdentifier: TimerNotification.repeatActionIdentifier)

        #expect(scheduler.scheduled == [TimerNotification.requestIdentifier])
        #expect(scheduler.intervals == [TimerNotification.duration])
    }

    @Test(arguments: [UNNotificationDefaultActionIdentifier, UNNotificationDismissActionIdentifier])
    func openingOrDismissingSchedulesNothing(actionIdentifier: String) async {
        let controller = TimerController(scheduler: scheduler)

        await controller.handle(actionIdentifier: actionIdentifier)

        #expect(scheduler.scheduled.isEmpty)
    }
}

@MainActor
private final class SchedulerSpy: NotificationScheduling {
    var isGranted = true
    private(set) var scheduled: [String] = []
    private(set) var intervals: [TimeInterval] = []

    func requestPermission() async throws -> Bool {
        isGranted
    }

    func schedule(_ request: sending UNNotificationRequest) async throws {
        scheduled.append(request.identifier)
        if let trigger = request.trigger as? UNTimeIntervalNotificationTrigger {
            intervals.append(trigger.timeInterval)
        }
    }
}
