using System.Text.Json;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record Meter(int Device, int? App, bool Details, ProgressBar Bar, TextBlock Reading, Grid Panel);
    private readonly List<Meter> _meters = [];
    private readonly List<(CheckBox Box, bool Input)> _peakSwitches = [];
    private readonly List<Func<bool>> _edits = [];
    private readonly DispatcherTimer _flowTimer = new();
    private long _rescanAt;
    private bool _flowFocused = true, _flowPaused, _ticking, _outputMeters, _inputMeters, _flowClosed;

    private CheckBox PeakSwitch(bool input)
    {
        var box = new CheckBox { Content = input ? "Live input peaks" : "Live output peaks",
            IsChecked = input ? _inputMeters : _outputMeters };
        _peakSwitches.Add((box, input));
        box.Click += async (_, _) =>
        {
            bool enable = box.IsChecked == true;
            box.IsChecked = input ? _inputMeters : _outputMeters;
            await GuardAsync(() => FlowWorkAsync(async () =>
            {
                if (enable && !await ConfirmAsync(input ? "Read microphone peaks?" : "Read playback peaks?",
                    input ? "Read current peak levels on active inputs while Inputs is in focus. No audio samples are saved."
                          : "Read playback peaks while Mixer or Outputs is in focus. Flow never records audio.", "Enable")) return;
                if (input) _inputMeters = enable;
                else _outputMeters = enable;
                foreach (var (control, isInput) in _peakSwitches)
                    if (input == isInput) control.IsChecked = enable;
                UpdateFlowTimer();
            }));
        };
        return box;
    }

    private Grid FlowMeter(int device, int? app, bool details, string target)
    {
        var bar = new ProgressBar { Minimum = 0, Maximum = 100, VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(bar, $"{target} peak percent");
        var reading = RustyUi.Cell("Waiting…", numeric: true, muted: true);
        reading.MinWidth = 100;
        var panel = Row(Caption("Peak"), bar, reading);
        _meters.Add(new Meter(device, app, details, bar, reading, panel));
        return panel;
    }

    private void UpdateFlowTimer()
    {
        _flowTimer.Stop();
        if (_flowClosed) return;
        bool live = _flowFocused && !_flowPaused && _flowPage <= InputsPage;
        foreach (var meter in _meters)
        {
            bool input = _mix?.Devices[meter.Device].Input == true;
            meter.Panel.Visibility = ShowIf(live && (input ? _flowPage == InputsPage && _inputMeters
                : _flowPage != InputsPage && _outputMeters));
        }
        if (AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized }) return;
        if (_flowPage == PlayersPage && _playerOpen) _flowTimer.Interval = TimeSpan.FromMilliseconds(900);
        else if (_mix != null && _flowPage <= InputsPage && !_flowPaused)
        {
            bool peaks = live && (_flowPage == InputsPage ? _inputMeters : _outputMeters);
            _flowTimer.Interval = TimeSpan.FromMilliseconds(peaks ? 120 : _flowFocused ? 500 : 2000);
        }
        else return;
        _flowTimer.Start();
    }

    private async Task TickFlowAsync()
    {
        if (_flowClosed || _flowBusy || _ticking) return;
        _ticking = true;
        int generation = _mediaGeneration;
        int page = _flowPage;
        try
        {
            if (page == PlayersPage && _playerOpen)
            {
                var result = await CallAsync(new { op = "pollPlayers" });
                if (!_flowClosed && _mediaGeneration == generation && result.ValueKind == JsonValueKind.Object)
                    RenderPlayers(generation, result);
                return;
            }
            if (_mix is not { } mix || page > InputsPage || _flowPaused) return;
            long now = Environment.TickCount64;
            bool rescan = now >= _rescanAt && !_edits.Any(active => active())
                && _mixSearch?.FocusState is null or FocusState.Unfocused;
            bool outputs = _flowFocused && page != InputsPage && _outputMeters;
            bool inputs = _flowFocused && page == InputsPage && mix.Inputs && _inputMeters;
            if (!rescan && !outputs && !inputs) return;
            var response = await CallAsync(new
            {
                op = "watch", revision = mix.Revision, details = page != MixerPage, outputs, inputs,
                consent = inputs || outputs, rescan
            });
            if (_flowClosed || _mix != mix) return;
            if (rescan) _rescanAt = now + 2500;
            if (response.GetProperty("state") is { ValueKind: JsonValueKind.Object } state)
            {
                var next = state.Deserialize<Mix>(JsonSerializerOptions.Web)
                    ?? throw new InvalidDataException("Couldn’t read mixer levels. Refresh to retry.");
                ShowMix(next);
                if (_flowPage == ProfilesPage) await LoadProfilesAsync(next);
            }
            if (_flowPage != page || !outputs && !inputs) return;
            var samples = response.GetProperty("samples");
            foreach (var meter in _meters)
            {
                if (meter.Details != (page != MixerPage) || meter.Panel.Visibility != Visibility.Visible) continue;
                var device = samples[meter.Device];
                var sample = meter.App is int index ? device.GetProperty("apps")[index] : device.GetProperty("level");
                bool valid = sample.ValueKind == JsonValueKind.Number;
                int value = valid ? sample.GetInt32() : 0;
                meter.Bar.Value = value;
                meter.Bar.ShowError = value >= 96;
                meter.Reading.Text = valid ? $"{value}%" : "Idle or no meter";
            }
        }
        catch (Exception ex)
        {
            if (_flowClosed) return;
            if (page == PlayersPage)
            {
                if (generation != _mediaGeneration) return;
                await GuardAsync(LeavePlayersAsync);
            }
            else
            {
                _flowPaused = true;
                UpdateFlowTimer();
            }
            Notify($"Updates paused. Refresh or reconnect. {ex.Message}", InfoBarSeverity.Warning);
        }
        finally { _ticking = false; }
    }

    partial void OnPreviewClosed()
    {
        _flowClosed = true;
        _flowTimer.Stop();
        ReleaseMixerShortcut();
    }
}
