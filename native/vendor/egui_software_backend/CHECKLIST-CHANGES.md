CheckList's copy of egui_software_backend 0.0.3 (MIT OR Apache-2.0, https://github.com/DGriffin91/egui_software_backend).
Two changes: `App::on_close_requested`, so closing the window can hide it to the tray instead of quitting, and `App::tick`, which runs on every repaint request even while the window is hidden.
