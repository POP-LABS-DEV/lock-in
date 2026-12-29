part of 'rule_editor_controller.dart';

extension RuleEditorControllerGate on RuleEditorController {
  bool get addBlocked => additions.any((addition) => addition.unfinished);

  void reorderLater(int displayIndex) {
    if (reordered || displayIndex >= lineOrder.length - 1) return;
    final stored = lineOrder[displayIndex];
    final next = [...lineOrder];
    next[displayIndex] = next[displayIndex + 1];
    next[displayIndex + 1] = stored;
    orderBefore = [...lineOrder];
    lineOrder = next;
    selectedLine = stored;
    reordered = true;
    reorderRedo = false;
    notifyChanged();
  }

  void undoReorder() {
    final previous = orderBefore;
    if (!reordered || previous == null) return;
    lineOrder = [...previous];
    reordered = false;
    reorderRedo = true;
    notifyChanged();
  }

  void redoReorder() {
    if (!reorderRedo) return;
    final display = lineOrder.indexOf(selectedLine);
    if (display < 0 || display >= lineOrder.length - 1) return;
    final next = [...lineOrder];
    final stored = next[display];
    next[display] = next[display + 1];
    next[display + 1] = stored;
    lineOrder = next;
    reordered = true;
    reorderRedo = false;
    notifyChanged();
  }

  void removeAt(int displayIndex) {
    if (childRemoved || lineOrder.length < 2) return;
    if (displayIndex < 0 || displayIndex >= lineOrder.length) return;
    final stored = lineOrder[displayIndex];
    final next = [...lineOrder]..removeAt(displayIndex);
    final selected = displayIndex < next.length
        ? next[displayIndex]
        : next.last;
    removeOrderBefore = [...lineOrder];
    removedStored = stored;
    lineOrder = next;
    selectedLine = selected;
    childRemoved = true;
    removeRedo = false;
    notifyChanged();
  }

  void undoRemove() {
    final previous = removeOrderBefore;
    if (!childRemoved || previous == null) return;
    lineOrder = [...previous];
    childRemoved = false;
    removeRedo = true;
    notifyChanged();
  }

  void redoRemove() {
    if (!removeRedo || removedStored < 0 || lineOrder.length < 2) return;
    final display = lineOrder.indexOf(removedStored);
    if (display < 0) return;
    final next = [...lineOrder]..removeAt(display);
    final selected = display < next.length ? next[display] : next.last;
    lineOrder = next;
    selectedLine = selected;
    childRemoved = true;
    removeRedo = false;
    notifyChanged();
  }

  void toggleAdd() {
    addPicker = !addPicker;
    notifyChanged();
  }

  void selectStored(int stored) {
    selectedAddition = null;
    selectedLine = stored;
    notifyChanged();
  }

  void pickKind(GateAddKind kind) {
    addPicker = false;
    final selected = selectedAddition;
    final group =
        (selected != null &&
            selected >= 0 &&
            selected < additions.length &&
            additions[selected].isGroup)
        ? additions[selected]
        : null;
    final addition = GateAddition(
      kind: kind,
      nodeId: _mintNodeId(group?.nodeId ?? ''),
      path: group?.path ?? const [],
    );
    if (group == null) {
      additions = [...additions, addition];
      selectedAddition = additions.length - 1;
      notifyChanged();
      return;
    }
    final next = [...additions];
    next[selected!] = group.copyWith(children: [...group.children, addition]);
    additions = next;
    notifyChanged();
  }

  String _mintNodeId(String parent) =>
      '${parent.isEmpty ? 'root' : parent}_${_additionSeq++}';

  void pickNot() {
    addPicker = false;
    final selected = selectedAddition;
    if (selected != null && selected >= 0 && selected < additions.length) {
      final next = [...additions];
      next[selected] = next[selected].copyWith(negated: true);
      additions = next;
      notifyChanged();
      return;
    }
    if (selectedLine < 0) {
      notifyChanged();
      return;
    }
    wrapNotAt = selectedLine;
    notifyChanged();
  }

  void removeAdded(int index) {
    if (index < 0 || index >= additions.length) return;
    additions = [...additions]..removeAt(index);
    selectedAddition = null;
    notifyChanged();
  }

  void editAdded(int index, GateAddition next) {
    if (index < 0 || index >= additions.length) return;
    final copy = [...additions];
    copy[index] = next;
    additions = copy;
    notifyChanged();
  }

  void duplicateQuota() {
    if (quotaCopy) return;
    quotaCopy = true;
    quotaRedo = false;
    notifyChanged();
  }

  void undoDuplicateQuota() {
    if (!quotaCopy) return;
    quotaCopy = false;
    quotaRedo = true;
    notifyChanged();
  }

  void redoDuplicateQuota() {
    if (!quotaRedo) return;
    quotaCopy = true;
    quotaRedo = false;
    notifyChanged();
  }
}
