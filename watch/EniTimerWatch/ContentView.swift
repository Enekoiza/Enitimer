import SwiftUI

struct ContentView: View {
    let controller: TimerController

    var body: some View {
        VStack(spacing: 12) {
            Button("Iniciar 1 min") {
                Task { await controller.start() }
            }

            if controller.isPermissionDenied {
                Text("Activa las notificaciones de EniTimer en Ajustes.")
                    .font(.footnote)
                    .multilineTextAlignment(.center)
            }
        }
    }
}
