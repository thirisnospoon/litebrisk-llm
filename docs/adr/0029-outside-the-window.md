# 0029. A notification and a shortcut outside the window

Accepted, 2026-12-29.

## Decision

Two things reach the user while another program is in front. Both are off until turned on in
Settings > General.

- **A notification when a long reply is done.** It shows when the reply took 15 seconds or
  more, the window is not in front, and the user did not stop the reply. It says that a reply
  is ready or that it stopped with an error, and nothing else: no text and no chat title, which
  is the first line of the chat. A click brings the window up.
- **A shortcut that brings the window up.** One of three: Ctrl+Alt+Space, Ctrl+Shift+Space or
  Ctrl+Shift+F11.

### The listener

Windows reports both through messages to a window. `platform::listener` owns one hidden
message-only window on the main thread, made when the first of the two is needed. The message
loop of the main thread, which waits for messages as it is, delivers them. There is no thread,
no timer and no polling, and the app does not see any key but its own shortcut. The window
passes an event into a channel, and a task on the main thread acts on it once nothing is
borrowed: bringing a window up makes Windows call back into it.

### The notification

`Shell_NotifyIconW`, with `NIIF_RESPECT_QUIET_TIME`, so that Windows holds it back during Do not
disturb. It comes with an icon near the clock, which goes when the user comes back to the
window, clicks it, or closes the app.

It starts off like every switch in this app: a notification can appear while the screen is
shared, and it interrupts other work. Someone who leaves long replies running turns it on
once.

### The shortcut

`RegisterHotKey`. When another program has the keys, choosing them fails with a message and the
earlier choice stays. When they are taken at start, a notice says so and the setting is kept,
since the other program may be gone next time.

## Rejected

- WinRT toasts: they need an app id registered with a Start menu shortcut, which the portable
  copy does not have.
- A low-level keyboard hook: it sees everything typed in every program.
- Any key combination: it needs a recorder and checks against the layouts, where Ctrl+Alt is
  AltGr and types letters. Three that type nothing are enough to get around a program that has
  one.
- A thread with its own message loop: a second place for state, for messages the main thread
  receives just as well.

## Failure modes

- Windows does not take the notification, or notifications are off in Windows: nothing shows.
  The reply is in the chat all the same.
- Explorer restarts: the icon is lost, and with it the click.
- The app crashes: Windows removes the icon when the pointer passes over it, and frees the
  shortcut at once.
- The app is closed: the shortcut does nothing. It does not start the app.
