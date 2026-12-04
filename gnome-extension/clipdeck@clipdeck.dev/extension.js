import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import St from 'gi://St';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';

const CLIP = Meta.SelectionType.SELECTION_CLIPBOARD;
const MAX_BYTES = 20 * 1024 * 1024;
const encoder = new TextEncoder();
const decoder = new TextDecoder();

function isPopup(win) {
    return win && [win.get_wm_class(), win.get_gtk_application_id()].includes('clipdeck');
}
function placement(pointer, start, extent, size) {
    const preferred = pointer + 8 + size <= start + extent ? pointer + 8 : pointer - 8 - size;
    return Math.max(start, Math.min(preferred, start + extent - size));
}
function transfer(selection, mime, limit, cancel) {
    return new Promise((resolve, reject) => {
        const out = Gio.MemoryOutputStream.new_resizable();
        selection.transfer_async(CLIP, mime, limit + 1, out, cancel, (source, result) => {
            try {
                source.transfer_finish(result);
                out.close(null);
                if (out.get_data_size() > limit) {
                    throw new Error('クリップボードのサイズが上限を超えました');
                }
                resolve(out.steal_as_bytes().get_data());
            } catch (e) {
                reject(e);
            }
        });
    });
}

export default class ClipDeck extends Extension {
    enable() {
        this._enabled = true;
        this._signalOwner = new Clutter.Actor();
        this._signals = [];
        this._timers = new Set();
        this._delay = 100;
        this._ownWriteGen = 0;
        this._ownWrite = false;
        this._keyboard = Clutter.get_default_backend().get_default_seat()
            .create_virtual_device(Clutter.InputDeviceType.KEYBOARD_DEVICE);
        this._selection = global.display.get_selection();
        this._signal(this._selection, 'owner-changed', (_selection, type, owner) => {
            if (type !== CLIP) {
                return;
            }
            this._captureCancel?.cancel();
            if (this._ownWrite || !owner || !this._connection) {
                return;
            }
            const cancel = new Gio.Cancellable();
            this._captureCancel = cancel;
            this._capture(cancel).catch(e => {
                if (!cancel.is_cancelled()) {
                    console.debug('ClipDeck:', e.message);
                }
            });
        });
        this._signal(global.display, 'notify::focus-window', () => this._focusChanged());
        this._signal(global.display, 'window-created', (_display, win) => {
            if (isPopup(win)) {
                this._place(win);
            }
        });
        this._signal(global.window_manager, 'map', (_wm, actor) => {
            const win = actor.meta_window;
            if (!isPopup(win)) {
                return;
            }
            this._place(win);
            actor.connectObject('first-frame', () => this._place(win), this._signalOwner);
        });
        Main.wm.addKeybinding('toggle-popup', this.getSettings(),
            Meta.KeyBindingFlags.IGNORE_AUTOREPEAT,
            Shell.ActionMode.NORMAL | Shell.ActionMode.OVERVIEW, () => this._toggle());
        this._connect();
    }
    _signal(obj, name, cb) {
        this._signals.push([obj, obj.connect(name, cb)]);
    }
    _later(ms, cb) {
        const id = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
            this._timers.delete(id);
            cb();
            return GLib.SOURCE_REMOVE;
        });
        this._timers.add(id);
    }
    _connect() {
        const token = new Gio.Cancellable();
        this._token = token;
        const address = Gio.UnixSocketAddress.new(GLib.build_filenamev([
            GLib.get_user_runtime_dir(), 'clipdeck-bridge.sock',
        ]));
        new Gio.SocketClient().connect_async(address, token, (client, result) => {
            try {
                const connection = client.connect_finish(result);
                if (token !== this._token) {
                    connection.close(null);
                    return;
                }
                this._connection = connection;
                this._delay = 100;
                this._queue = [];
                this._writing = false;
                this._focusChanged();
                const input = new Gio.DataInputStream({base_stream: connection.get_input_stream()});
                this._read(input, token);
            } catch {
                this._disconnect(token);
            }
        });
    }
    _disconnect(token) {
        if (!token || token !== this._token) {
            return;
        }
        this._token = null;
        token.cancel();
        this._captureCancel?.cancel();
        this._connection?.close_async(GLib.PRIORITY_DEFAULT, null, (conn, result) => {
            try { conn.close_finish(result); } catch (e) { console.debug(e.message); }
        });
        this._connection = null;
        this._queue = [];
        if (this._enabled) {
            this._later(this._delay, () => this._connect());
            this._delay = Math.min(5000, this._delay * 2);
        }
    }
    _read(input, token) {
        input.read_line_async(GLib.PRIORITY_DEFAULT, token, (stream, result) => {
            try {
                const [line] = stream.read_line_finish_utf8(result);
                if (line === null || token !== this._token) {
                    this._disconnect(token);
                    return;
                }
                this._dispatch(JSON.parse(line));
                this._read(input, token);
            } catch {
                this._disconnect(token);
            }
        });
    }
    _send(message) {
        if (!this._connection) {
            return;
        }
        const bytes = encoder.encode(JSON.stringify(message) + '\n');
        if (bytes.length > 32 * 1024 * 1024) {
            return;
        }
        this._queue.push(bytes);
        if (!this._writing) {
            this._flush(this._token);
        }
    }
    _flush(token) {
        const bytes = this._queue.shift();
        this._writing = Boolean(bytes);
        if (!bytes) {
            return;
        }
        this._connection.get_output_stream().write_all_async(bytes, GLib.PRIORITY_DEFAULT, token,
            (output, result) => {
                try {
                    output.write_all_finish(result);
                    if (token === this._token) {
                        this._flush(token);
                    }
                } catch {
                    this._disconnect(token);
                }
            });
    }
    _focusChanged() {
        const win = global.display.focus_window;
        if (win && !isPopup(win)) {
            this._previousWindow = win;
            this._send({type: 'focus_changed', focused_app: win.get_wm_class()});
        }
    }
    _toggle() {
        const focus = global.display.focus_window;
        if (focus && !isPopup(focus)) {
            this._previousWindow = focus;
        }
        const [x, y] = global.get_pointer();
        const monitor = global.display.get_current_monitor();
        const area = Main.layoutManager.getWorkAreaForMonitor(monitor);
        const rect = {x: area.x, y: area.y, width: area.width, height: area.height};
        this._anchor = {x, y, rect};
        this._send({type: 'toggle_popup', pointer_x: x, pointer_y: y, monitor_rect: rect,
            scale: global.display.get_monitor_scale(monitor),
            focused_app: this._previousWindow?.get_wm_class() ?? null});
    }
    _place(win) {
        if (!this._anchor) {
            return;
        }
        const {x, y, rect} = this._anchor;
        const size = win.get_frame_rect();
        win.make_above();
        win.stick();
        win.move_frame(false, placement(x, rect.x, rect.width, size.width),
            placement(y, rect.y, rect.height, size.height));
        win.activate(global.get_current_time());
    }
    async _capture(cancel) {
        const selection = this._selection;
        const types = selection.get_mimetypes(CLIP);
        const app = global.display.focus_window?.get_wm_class() ?? null;
        let remaining = MAX_BYTES;
        const read = async mime => {
            const bytes = await transfer(selection, mime, remaining, cancel);
            remaining -= bytes.length;
            return bytes;
        };
        const hint = types.find(t => t.toLowerCase() === 'x-kde-passwordmanagerhint');
        if (hint && decoder.decode(await read(hint)).replace(/\0/g, '').trim().toLowerCase() === 'secret') {
            return;
        }
        const image = ['image/png', 'image/jpeg', 'image/webp'].find(t => types.includes(t));
        const plain = ['text/plain;charset=utf-8', 'text/plain', 'UTF8_STRING'].find(t => types.includes(t));
        const uri = types.includes('text/uri-list');
        const html = types.includes('text/html');
        const mime = image ?? (uri ? 'text/uri-list' : html ? 'text/html' : plain);
        if (!mime) {
            return;
        }
        const msg = {type: 'clipboard_changed', mime_type: mime, mime_types: types, source_app: app};
        if (image) {
            msg.data_base64 = GLib.base64_encode(await read(image));
        } else {
            if (uri || plain) {
                msg.text = decoder.decode(await read(uri ? 'text/uri-list' : plain));
            }
            if (html) {
                msg.html = decoder.decode(await read('text/html'));
            }
        }
        if (!cancel.is_cancelled()) {
            this._send(msg);
        }
    }
    _restore() {
        const win = this._previousWindow;
        if (win?.get_compositor_private()) {
            win.activate(global.get_current_time());
        }
    }
    _dispatch(message) {
        switch (message.type) {
        case 'prepare_popup': this._toggle(); break;
        case 'restore_focus': this._restore(); break;
        case 'paste_command': this._paste(message); break;
        }
    }
    _paste(msg) {
        const bytes = GLib.base64_decode(msg.data_base64);
        const clipboard = St.Clipboard.get_default();
        const gen = ++this._ownWriteGen;
        this._ownWrite = true;
        try {
            // St.Clipboard.set_content は単一 MIME しか提供できないため、HTML とプレーンテキストが
            // 共存する項目はどの入力欄でも確実に貼り付けられる set_text を優先する
            if (msg.mime_type === 'text/html' && msg.plain_text_base64) {
                const plain = GLib.base64_decode(msg.plain_text_base64);
                clipboard.set_text(St.ClipboardType.CLIPBOARD, decoder.decode(plain));
            } else if (msg.mime_type.startsWith('text/plain')) {
                clipboard.set_text(St.ClipboardType.CLIPBOARD, decoder.decode(bytes));
            } else {
                clipboard.set_content(St.ClipboardType.CLIPBOARD, msg.mime_type, new GLib.Bytes(bytes));
            }
        } finally {
            this._later(250, () => {
                if (this._ownWriteGen === gen) {
                    this._ownWrite = false;
                }
            });
        }
        if (msg.copy_only) {
            return;
        }
        const current = global.display.focus_window;
        const target = current && !isPopup(current) ? current : this._previousWindow;
        if (!target?.get_compositor_private()) {
            return;
        }
        target.activate(global.get_current_time());
        const delays = [30, 30, 40, 50];
        const sendKeys = () => {
            const key = (symbol, down) => this._keyboard.notify_keyval(GLib.get_monotonic_time(),
                symbol, down ? Clutter.KeyState.PRESSED : Clutter.KeyState.RELEASED);
            for (const mod of ['Super_L', 'Super_R', 'Alt_L', 'Alt_R', 'Shift_L', 'Shift_R', 'Control_L', 'Control_R']) {
                key(Clutter['KEY_' + mod], false);
            }
            key(Clutter.KEY_Control_L, true);
            if (msg.use_terminal_paste) {
                key(Clutter.KEY_Shift_L, true);
            }
            key(Clutter.KEY_v, true);
            key(Clutter.KEY_v, false);
            if (msg.use_terminal_paste) {
                key(Clutter.KEY_Shift_L, false);
            }
            key(Clutter.KEY_Control_L, false);
        };
        const waitFocus = attempt => {
            if (!this._enabled) {
                return;
            }
            if (global.display.focus_window === target) {
                sendKeys();
                return;
            }
            if (attempt < delays.length) {
                target.activate(global.get_current_time());
                this._later(delays[attempt], () => waitFocus(attempt + 1));
            }
        };
        this._later(delays[0], () => waitFocus(1));
    }
    disable() {
        this._enabled = false;
        Main.wm.removeKeybinding('toggle-popup');
        for (const [obj, id] of this._signals) {
            obj.disconnect(id);
        }
        this._signals = [];
        this._signalOwner.destroy();
        for (const id of this._timers) {
            GLib.Source.remove(id);
        }
        this._timers.clear();
        this._disconnect(this._token);
        this._captureCancel = this._previousWindow = this._selection = this._anchor = this._keyboard = null;
    }
}
