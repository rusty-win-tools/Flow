using System.Runtime.InteropServices;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml.Controls;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private const int MixerShortcut = 0x466C;
    private const uint HotKeyMessage = 0x0312;
    private const uint ControlAltNoRepeat = 0x4003;
    private delegate nint SubclassCallback(nint hwnd, uint message, nuint wParam, nint lParam, nuint id, nuint data);
    private SubclassCallback? _shortcutProc;
    private bool _shortcutEnabled;

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool RegisterHotKey(nint hwnd, int id, uint modifiers, uint key);
    [DllImport("user32.dll")]
    private static extern bool UnregisterHotKey(nint hwnd, int id);
    [DllImport("comctl32.dll", ExactSpelling = true)]
    private static extern bool SetWindowSubclass(nint hwnd, SubclassCallback proc, nuint id, nuint data);
    [DllImport("comctl32.dll", ExactSpelling = true)]
    private static extern bool RemoveWindowSubclass(nint hwnd, SubclassCallback proc, nuint id);
    [DllImport("comctl32.dll", ExactSpelling = true)]
    private static extern nint DefSubclassProc(nint hwnd, uint message, nuint wParam, nint lParam);

    private StackPanel BuildShortcuts()
    {
        var status = FlowNote("Window only. The shortcut is not reserved in other apps.");
        var enable = FlowButton("Enable system shortcut", async () =>
        {
            if (_shortcutEnabled) return;
            if (!await ConfirmAsync("Reserve Ctrl+Alt+M?",
                "Windows will send Ctrl+Alt+M to Flow while it runs, even in other apps. This only brings Mixer forward; it won’t connect or change audio. Disable at any time or close Flow.", "Enable")) return;
            _shortcutProc ??= OnMixerShortcut;
            if (!SetWindowSubclass(Hwnd, _shortcutProc, MixerShortcut, 0))
                throw new InvalidOperationException("Could not receive Windows shortcuts.");
            if (!RegisterHotKey(Hwnd, MixerShortcut, ControlAltNoRepeat, (uint)VirtualKey.M))
            {
                ReleaseMixerShortcut();
                throw new InvalidOperationException("Ctrl+Alt+M is unavailable. Another app may already use it.");
            }
            _shortcutEnabled = true;
            status.Text = "Ctrl+Alt+M is reserved until you disable it or exit Flow.";
        });
        var disable = FlowButton("Disable", () =>
        {
            if (!ReleaseMixerShortcut())
                throw new InvalidOperationException("Windows could not release the shortcut. Close Flow to release it.");
            status.Text = "Window only. The shortcut is not reserved in other apps.";
            return Task.CompletedTask;
        });
        static StackPanel Keys(string title, params (string Key, string Action)[] shortcuts)
        {
            var panel = FlowStack(FlowTitle(title));
            foreach (var (key, action) in shortcuts)
                panel.Children.Add(RustyUi.Cells((RustyUi.Cell(key), 1.25), (FlowNote(action), 1.75)));
            return panel;
        }
        var flow = Keys("Inside Flow", ("Ctrl+F", "Find an app"), ("F5", "Refresh"),
            ("Ctrl+Shift+M", "Open Playback"), ("Ctrl+B", "Toggle navigation"));
        var player = Keys("Selected player", ("Ctrl+Space", "Review Play or Pause"),
            ("Ctrl+Left", "Review Previous"), ("Ctrl+Right", "Review Next"));
        player.Children.Add(FlowNote("Select a session in Playback first. Shortcuts never send system-wide media keys."));
        return FlowStack(Card(RustyUi.Pair(FlowStack(FlowTitle("Bring Mixer forward · Ctrl+Alt+M"), status),
            RustyUi.Toolbar(enable, disable), 670, 1.3)), RustyUi.Pair(Card(flow), Card(player), 660));
    }

    private bool ReleaseMixerShortcut()
    {
        if (_shortcutEnabled && !UnregisterHotKey(Hwnd, MixerShortcut)) return false;
        _shortcutEnabled = false;
        if (_shortcutProc != null && RemoveWindowSubclass(Hwnd, _shortcutProc, MixerShortcut)) _shortcutProc = null;
        return true;
    }

    private nint OnMixerShortcut(nint hwnd, uint message, nuint wParam, nint lParam, nuint id, nuint data)
    {
        if (message != HotKeyMessage || wParam != MixerShortcut || !_shortcutEnabled)
            return DefSubclassProc(hwnd, message, wParam, lParam);
        DispatcherQueue.TryEnqueue(() =>
        {
            if (_flowClosed || !_shortcutEnabled || _flowBusy || hostDialog || hostCheckingClose || hostClosing) return;
            if (AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized } presenter)
                presenter.Restore();
            Activate();
            GoTo(0);
        });
        return 0;
    }
}
