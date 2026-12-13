# Layers view

Layers is a list presentation of Symphony’s existing scene graph. Nodes
and Layers share selection, history, properties and wiring. Switching the
presentation preserves the scene and the current selection.

## Interaction references

- [Photoshop Layers](https://helpx.adobe.com/photoshop/desktop/create-manage-layers/create-layer-compositions/create-layers-and-layer-groups.html)
  gives drawing layers a predictable stacking order and familiar group
  controls. Symphony keeps visibility, thumbnails and names aligned and
  reserves its footer for layer creation and deletion.
- [Krita Layers](https://docs.krita.org/en/reference_manual/dockers/layers.html)
  demonstrates why different layer roles and their dependencies need
  readable names. Symphony shows node types and preserves its actual
  groups and shared dependencies.
- [After Effects layer properties](https://helpx.adobe.com/after-effects/desktop/work-with-layers/layer-properties/layer-properties.html)
  keeps ordinary rows compact and reveals relationships where they are
  used. Symphony exposes input editing and destinations for the selected
  item while retaining the existing typed connection and undo rules.
- [Clip Studio Paint layer search](https://help.clip-studio.com/en-us/manual_en/180_layers/Search_Layer_palette.htm)
  motivates filtering by name and kind in crowded projects. Filtering
  only affects the panel.

## First implementation

Use the same connected hierarchy as the Timeline. Shared pegs contain
their drawing layers, and drawing rows contain their effects. Branches
can fold without changing the graph. Unattached nodes remain reachable
as individual rows, with their type at the trailing edge. Keep
the filter above the scrolling list and let it match names, types and
group paths. While filtering, disable drag restacking so hidden rows
cannot make a drop destination ambiguous.

The selected node exposes its input menu and destination links below its
row. Use the existing Node Properties and graph edits. Show shared nodes
once in the list, including disconnected nodes. Preserve custom
Composite wiring and use the Composite’s inputs for changes to its
stack. Use Symphony’s dark, compact rows, selection accent and existing
menu widgets.

Verify a loose effect is reachable, a connection can be found through
the filter, and a shared or grouped node can be selected from either
presentation. Follow up with lock and visibility batches, and direct
opacity and blend controls once a layer has a well-defined output in
branched graphs.
