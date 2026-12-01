# Standard Windows controls

The window uses the controls Windows provides, and only the level meters are custom drawn. Keyboard access, screen readers, high contrast and scaling then come from Windows instead of being rebuilt and maintained here, and nothing is added to the exe.

The cost is a plain look. If it turns out too dated, Slint is the fallback. The engine is a separate library so that only the window would need to change.
