import FamilyControls
import SwiftUI
import UIKit

final class FamilyActivityPickerHost: UIHostingController<FamilyActivityPickerView> {
  init(onSave: @escaping (FamilyActivitySelection) -> Void) {
    super.init(rootView: FamilyActivityPickerView(onSave: onSave))
  }

  @available(*, unavailable)
  required init?(coder: NSCoder) {
    fatalError("init(coder:) is unused")
  }
}

struct FamilyActivityPickerView: View {
  @Environment(\.dismiss) private var dismiss
  @State private var selection = TokenStore.selection()
  let onSave: (FamilyActivitySelection) -> Void

  var body: some View {
    NavigationView {
      FamilyActivityPicker(selection: $selection)
        .navigationTitle("Apps Lock-In Can Shield")
        .toolbar {
          ToolbarItem(placement: .cancellationAction) {
            Button("Cancel") { dismiss() }
          }
          ToolbarItem(placement: .confirmationAction) {
            Button("Save") {
              onSave(selection)
              dismiss()
            }
          }
        }
    }
  }
}
