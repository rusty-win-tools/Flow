using System.Text.Json;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Automation;
using Microsoft.UI.Xaml.Controls;
using Windows.System;

namespace RustyPreview;

public sealed partial class MainWindow
{
    private sealed record Level(int Volume, bool Muted)
    {
        public override string ToString() => $"{Volume}% · {(Muted ? "Muted" : "Unmuted")}";
    }
    private sealed record Group(string Name, string Key, Level Level, int Active, int Count, bool Mixed, int? Peak);
    private sealed record Device(string Name, string Id, bool Input, bool Standard, bool Calls, Level? Level, int? Peak,
        int[] Channels, bool Loaded, Group[] Apps);
    private sealed record Mix(Device[] Devices, int? Selected, ulong Revision, bool Pinned, bool Inputs);
    private sealed record SavedLevel(string Name, Level Level);
    private sealed record Profile(string Name, string Output, Level Master, int Count, bool Available, bool Connected, SavedLevel[] Matches);
    private sealed record AppChange(string Name, string Key, Level Current, Level Target, int Count, bool Mixed);
    private sealed record ProfileReview(string Output, string Id, Level Current, Level Target, AppChange[] Apps, int Unavailable);
    private sealed record Transport(string Label, bool Enabled);
    private sealed record Player(ulong Id, string Source, string Title, string Artist, string Album, string Subtitle,
        string Status, string? Blocked, Transport[] Actions);

    private const int MixerPage = 0, OutputsPage = 1, InputsPage = 2, ProfilesPage = 3, PlayersPage = 4;
    private readonly StackPanel _mixPage = new() { Spacing = 12 };
    private readonly StackPanel _outputPage = new() { Spacing = 12 };
    private readonly StackPanel _inputPage = new() { Spacing = 12 };
    private readonly StackPanel _profilePage = new() { Spacing = 12 };
    private readonly StackPanel _playerPage = new() { Spacing = 12 };
    private Mix? _mix;
    private TextBox? _mixSearch;
    private bool _flowBusy, _playerOpen, _activeOnly;
    private int _flowPage, _mediaGeneration;
    private string _filter = "";
    private string _profileDraft = "";

    private void BuildPages()
    {
        void Page(string title, string glyph, int index, StackPanel body) =>
            AddPage(title, glyph, new ScrollViewer { Content = body }, () => EnterFlowAsync(index));
        Page("Mixer", "\uE995", MixerPage, _mixPage);
        Page("Outputs", "\uE767", OutputsPage, _outputPage);
        Page("Inputs", "\uE720", InputsPage, _inputPage);
        Page("Profiles", "\uE8F1", ProfilesPage, _profilePage);
        Page("Playback", "\uE768", PlayersPage, _playerPage);
        Page("Shortcuts", "\uE765", 5, BuildShortcuts());
        CanClosePreviewAsync = async () => !_flowBusy && (_profileDraft.Length == 0 ||
            await ConfirmAsync("Discard profile name?", "The draft name has not been saved as a mix.", "Discard"));
        AddAccelerator(VirtualKey.M, VirtualKeyModifiers.Control | VirtualKeyModifiers.Menu, () => GoTo(MixerPage));
        AddAccelerator(VirtualKey.M, VirtualKeyModifiers.Control | VirtualKeyModifiers.Shift, () => GoTo(PlayersPage));
        foreach (var (key, index) in new[] { (VirtualKey.Left, 0), (VirtualKey.Space, 1), (VirtualKey.Right, 2) })
            AddAccelerator(key, VirtualKeyModifiers.Control, async () =>
            {
                if (_flowPage == PlayersPage && _playerOpen && _selectedPlayer is { } row && row.Actions[index].Enabled)
                    await GuardAsync(() => FlowWorkAsync(() => SendPlayerAsync(row, row.Actions[index], _mediaGeneration)));
            });
        AddAccelerator(VirtualKey.F5, VirtualKeyModifiers.None, async () =>
        {
            if (_flowPage == PlayersPage && _playerOpen) await GuardAsync(() => FlowWorkAsync(ReadPlayersAsync));
            else if (_flowPage == ProfilesPage && _mix == null)
                await GuardAsync(() => FlowWorkAsync(() => LoadProfilesAsync(null)));
            else if (_flowPage <= ProfilesPage && _mix != null)
                await GuardAsync(() => FlowWorkAsync(() => LoadMixAsync(new { op = "refresh" })));
        });
        AddAccelerator(VirtualKey.F, VirtualKeyModifiers.Control, () =>
        {
            GoTo(MixerPage);
            _mixSearch?.Focus(FocusState.Keyboard);
        });
        ShowConnect();
        ShowPlayerPrompt();
        _flowTimer.Tick += async (_, _) => await TickFlowAsync();
        Activated += (_, args) =>
        {
            _flowFocused = args.WindowActivationState != WindowActivationState.Deactivated;
            UpdateFlowTimer();
        };
        AppWindow.Changed += async (window, _) =>
        {
            UpdateFlowTimer();
            if (_playerOpen && window.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized })
                await GuardAsync(LeavePlayersAsync);
        };
    }

    private async Task EnterFlowAsync(int index)
    {
        _flowPage = index;
        if (index != PlayersPage && _playerOpen) await LeavePlayersAsync();
        UpdateFlowTimer();
        if (_flowPage == ProfilesPage) await LoadProfilesAsync(_mix);
    }

    private Button FlowButton(string title, Func<Task> run, bool primary = false) =>
        ActionButton(title, () => FlowWorkAsync(run), primary);

    private async Task FlowWorkAsync(Func<Task> run)
    {
        if (_flowBusy) return;
        _flowBusy = true;
        try { await run(); }
        finally { _flowBusy = false; }
    }

    private static StackPanel FlowStack(params UIElement[] children)
    {
        var stack = new StackPanel { Spacing = 9 };
        foreach (var child in children) stack.Children.Add(child);
        return stack;
    }

    private static StackPanel FlowRow(params UIElement[] children)
    {
        var stack = FlowStack(children);
        stack.Orientation = Orientation.Horizontal;
        return stack;
    }

    private static TextBlock FlowNote(string text)
    {
        var block = Caption(text);
        block.TextWrapping = TextWrapping.Wrap;
        return block;
    }

    private static TextBlock FlowTitle(string text)
    {
        var block = Heading(text);
        block.TextWrapping = TextWrapping.Wrap;
        return block;
    }

    private async Task<T> FlowAsync<T>(object request) =>
        (await CallAsync(request)).Deserialize<T>(JsonSerializerOptions.Web)
        ?? throw new InvalidDataException("No Flow result. Refresh and try again.");

    private void ShowConnect()
    {
        _mix = null;
        _mixSearch = null;
        _outputMeters = _inputMeters = false;
        _meters.Clear();
        _peakSwitches.Clear();
        _edits.Clear();
        UpdateFlowTimer();
        foreach (var page in new[] { _mixPage, _outputPage, _inputPage, _profilePage })
        {
            page.Children.Clear();
            page.Children.Add(Card(FlowStack(FlowTitle("Mix by application"),
                FlowNote("Group sessions on one output, adjust levels and save a mix for later. Input controls and player metadata require separate permission."),
                FlowButton("Connect to Windows audio", ConnectFlowAsync, true))));
        }
    }

    private async Task ConnectFlowAsync()
    {
        if (!await ConfirmAsync("Read audio settings?",
            "Refresh local output and input device names, output levels and app identities until disconnect. Live peaks are optional. No recording. Changes require confirmation.", "Connect")) return;
        await LoadMixAsync(new { op = "connect", consent = true });
    }

    private async Task LoadMixAsync(object request)
    {
        var state = await FlowAsync<Mix>(request);
        ShowMix(state);
        if (_flowPage == ProfilesPage) await LoadProfilesAsync(state);
    }

    private void ShowMix(Mix state)
    {
        _mix = state;
        if (!state.Inputs) _inputMeters = false;
        _meters.Clear();
        _peakSwitches.Clear();
        _edits.Clear();
        _rescanAt = Environment.TickCount64 + 2500;
        _flowPaused = false;
        foreach (var page in new[] { _mixPage, _outputPage, _inputPage, _profilePage })
        {
            page.Children.Clear();
            page.Children.Add(MixCommands());
        }
        RenderMixer(state);
        RenderDevices(state);
        UpdateFlowTimer();
    }

    private StackPanel MixCommands() => FlowRow(
        FlowButton("Refresh", () => LoadMixAsync(new { op = "refresh" })),
        FlowButton("Disconnect", async () =>
        {
            await CallAsync(new { op = "disconnect" });
            ShowConnect();
            if (_flowPage == ProfilesPage) await LoadProfilesAsync(null);
        }));

    private void RenderMixer(Mix state)
    {
        _mixSearch = null;
        var choose = new ComboBox { Header = "Output to inspect", HorizontalAlignment = HorizontalAlignment.Stretch };
        var indices = new List<int?> { null };
        choose.Items.Add("Follow Windows default");
        for (int i = 0; i < state.Devices.Length; i++)
        {
            var d = state.Devices[i];
            if (d.Input) continue;
            indices.Add(i);
            choose.Items.Add($"{d.Name}{(d.Standard ? "  ·  Default" : "")}");
        }
        int choice = state.Pinned && state.Selected != null ? indices.IndexOf(state.Selected) : 0;
        choose.SelectedIndex = choice;
        _edits.Add(() => choose.IsDropDownOpen || choose.SelectedIndex != choice);
        _mixPage.Children.Add(Card(FlowStack(choose, FlowRow(
            FlowButton("View mix", () => LoadMixAsync(new
            {
                op = "select", revision = state.Revision, device = indices[choose.SelectedIndex]
            }), true),
            FlowButton("Save mix & profiles", () => { GoTo(ProfilesPage); return Task.CompletedTask; })),
            FlowNote("Viewing a mix does not reroute playback. New sessions appear automatically while no change is being edited."),
            PeakSwitch(false))));
        if (state.Selected is not int selected)
        {
            _mixPage.Children.Add(FlowNote("Output unavailable. Connect a device, choose another output or follow the default and refresh."));
            return;
        }
        var device = state.Devices[selected];
        var master = FlowStack(FlowTitle(device.Name), FlowNote(device.Standard ? "Windows default output" : "Monitoring only"));
        ToolTipService.SetToolTip(master, device.Id);
        if (device.Level != null) master.Children.Add(LevelEditor(state, selected, null, "Master", device.Level, false));
        else master.Children.Add(FlowNote("Windows did not expose a master level."));
        _mixPage.Children.Add(Card(master));
        if (!device.Loaded)
        {
            _mixPage.Children.Add(FlowNote("Could not read application sessions. Start playback on this output and refresh."));
            return;
        }
        var search = new TextBox { Text = _filter, PlaceholderText = "Find an application", Width = 270 };
        _mixSearch = search;
        AutomationProperties.SetName(search, "Find an application");
        var active = new CheckBox { Content = "Active only", IsChecked = _activeOnly };
        _mixPage.Children.Add(FlowRow(search, active));
        var results = FlowNote("");
        _mixPage.Children.Add(results);
        var cards = new List<Border>();
        for (int i = 0; i < device.Apps.Length; i++)
        {
            var app = device.Apps[i];
            string mixed = app.Mixed ? "  ·  Mixed levels (highest shown)" : "";
            var card = Card(FlowStack(FlowTitle(app.Name), FlowNote($"{app.Active} of {app.Count} active{mixed}"),
                LevelEditor(state, selected, i, app.Name, app.Level, false)));
            ToolTipService.SetToolTip(card, app.Key);
            cards.Add(card);
            _mixPage.Children.Add(card);
        }
        void Filter()
        {
            _filter = search.Text;
            _activeOnly = active.IsChecked == true;
            int matches = 0;
            for (int i = 0; i < cards.Count; i++)
            {
                var app = device.Apps[i];
                bool visible = (!_activeOnly || app.Active > 0) && app.Name.Contains(_filter.Trim(), StringComparison.CurrentCultureIgnoreCase);
                cards[i].Visibility = visible ? Visibility.Visible : Visibility.Collapsed;
                if (visible) matches++;
            }
            results.Text = matches == 0 ? "No matching apps. Start playback and refresh, or change the filters."
                : $"{matches} application groups  ·  Each control affects all current sessions in the group.";
        }
        active.Click += (_, _) => Filter();
        search.TextChanged += (_, _) => Filter();
        Filter();
    }

    private FrameworkElement LevelEditor(Mix state, int device, int? app, string label, Level level, bool details)
    {
        var editor = FlowStack(FlowNote(level.ToString()));
        var slider = new Slider { Maximum = 100, Value = level.Volume, StepFrequency = 1 };
        _edits.Add(() => slider.Value != level.Volume);
        AutomationProperties.SetName(slider, $"{label} volume percent");
        var percent = Label($"{level.Volume}%");
        percent.Width = 56;
        slider.ValueChanged += (_, _) => percent.Text = $"{slider.Value:0}%";
        string target = $"{state.Devices[device].Name} · {label}";
        if (app is int group) target += $" ({state.Devices[device].Apps[group].Count} sessions)";
        var set = FlowButton("Set", () => ChangeFlowAsync(state, device, app, target,
            $"Set volume to {slider.Value:0}%.", new { kind = "volume", percent = (int)slider.Value }), true);
        var mute = FlowButton(level.Muted ? "Unmute" : "Mute", () => ChangeFlowAsync(state, device, app, target,
            level.Muted ? "Unmute this control." : "Mute this control.", new { kind = "mute", muted = !level.Muted }));
        AutomationProperties.SetName(set, $"Set {label} volume");
        AutomationProperties.SetName(mute, $"{mute.Content} {label}");
        editor.Children.Add(Row(percent, slider, FlowRow(set, mute)));
        editor.Children.Add(FlowMeter(device, app, details, target));
        return editor;
    }

    private async Task ChangeFlowAsync(Mix state, int device, int? app, string target, string change, object edit)
    {
        if (!await ConfirmAsync("Change Windows audio?", $"{target}\n{change}\n\nWindows can retain this setting after exit.", "Apply")) return;
        await LoadMixAsync(new { op = "set", revision = state.Revision, device, app, edit, consent = true });
        Notify("Windows audio updated.", InfoBarSeverity.Success);
    }

    private void RenderDevices(Mix state)
    {
        foreach (bool input in new[] { false, true })
        {
            var page = input ? _inputPage : _outputPage;
            page.Children.Add(FlowNote("Default covers Windows console and multimedia. Calls changes the communications role only. Some apps may need to be reopened."));
            page.Children.Add(FlowButton("Open Windows Sound settings", async () =>
            {
                if (await ConfirmAsync("Open Windows settings?", "Open Sound settings. Flow won’t change any settings.", "Open")
                    && !await Launcher.LaunchUriAsync(new Uri("ms-settings:sound")))
                    throw new InvalidOperationException("Could not open Windows Sound settings.");
            }));
            if (input)
            {
                page.Children.Add(FlowButton(state.Inputs ? "Hide input controls" : "Read input controls", async () =>
                {
                    if (!state.Inputs && !await ConfirmAsync("Read input levels?",
                        "Read microphone volume, mute and channel settings. Flow never captures samples or records audio.", "Allow")) return;
                    await LoadMixAsync(new { op = "inputs", revision = state.Revision, enabled = !state.Inputs, consent = true });
                }));
            }
            if (!input || state.Inputs) page.Children.Add(PeakSwitch(input));
            if (!state.Devices.Any(d => d.Input == input)) page.Children.Add(FlowNote("No connected devices."));
            for (int i = 0; i < state.Devices.Length; i++)
            {
                int index = i;
                var d = state.Devices[index];
                if (d.Input != input) continue;
                var card = FlowStack(FlowTitle(d.Name), FlowNote($"Connected{(d.Standard ? " · Default" : "")}{(d.Calls ? " · Calls" : "")}"));
                var identity = new TextBlock { Text = d.Id, TextWrapping = TextWrapping.Wrap, IsTextSelectionEnabled = true };
                card.Children.Add(new Expander { Header = "Device ID", Content = identity, HorizontalAlignment = HorizontalAlignment.Stretch });
                page.Children.Add(Card(card));
                if (input && !state.Inputs) continue;
                var roles = FlowRow();
                if (!d.Standard) roles.Children.Add(FlowButton("Make default", () => ChangeFlowAsync(state, index, null,
                    d.Name, "Use for Windows console and multimedia.", new { kind = "default", calls = false })));
                if (!d.Calls) roles.Children.Add(FlowButton("Use for calls", () => ChangeFlowAsync(state, index, null,
                    d.Name, "Use for Windows communications.", new { kind = "default", calls = true })));
                if (!input) roles.Children.Add(FlowButton("View mix", async () =>
                {
                    await LoadMixAsync(new { op = "select", revision = state.Revision, device = index });
                    GoTo(MixerPage);
                }));
                card.Children.Add(roles);
                if (d.Level != null) card.Children.Add(LevelEditor(state, index, null, input ? "Input" : "Output", d.Level, true));
                else card.Children.Add(FlowNote("Windows did not expose a volume control."));
                if (d.Channels.Length == 0) continue;
                var channels = FlowStack();
                for (int c = 0; c < d.Channels.Length; c++)
                {
                    int channel = c;
                    string name = d.Channels.Length == 2 ? (c == 0 ? "Left" : "Right") : $"Channel {c + 1}";
                    var slider = new Slider { Maximum = 100, Value = d.Channels[c], StepFrequency = 1 };
                    _edits.Add(() => slider.Value != d.Channels[channel]);
                    AutomationProperties.SetName(slider, $"{name} channel volume");
                    var apply = FlowButton($"Set {d.Channels[c]}%", () => ChangeFlowAsync(state, index, null, d.Name,
                        $"{name}: set to {slider.Value:0}%.", new { kind = "channel", channel, percent = (int)slider.Value }));
                    slider.ValueChanged += (_, _) => apply.Content = $"Set {slider.Value:0}%";
                    channels.Children.Add(Row(Label(name), slider, apply));
                }
                card.Children.Add(new Expander { Header = "Channel levels", Content = channels,
                    HorizontalAlignment = HorizontalAlignment.Stretch, HorizontalContentAlignment = HorizontalAlignment.Stretch });
            }
        }
    }

    private StackPanel ProfileCommands(Mix? state) => state == null
        ? FlowRow(FlowButton("Refresh", () => LoadProfilesAsync(null)), FlowButton("Connect to Windows audio", ConnectFlowAsync, true))
        : MixCommands();

    private async Task LoadProfilesAsync(Mix? state)
    {
        _profilePage.Children.Clear();
        _profilePage.Children.Add(ProfileCommands(state));
        var wait = new ProgressBar { IsIndeterminate = true };
        _profilePage.Children.Add(wait);
        try
        {
            var profiles = await FlowAsync<Profile[]>(new { op = "profiles", revision = state?.Revision });
            if (_mix == state) ShowProfiles(state, profiles);
        }
        finally
        {
            if (_profilePage.Children.Contains(wait)) _profilePage.Children.Remove(wait);
        }
    }

    private void ShowProfiles(Mix? state, Profile[] profiles)
    {
        _profilePage.Children.Clear();
        _profilePage.Children.Add(ProfileCommands(state));
        if (state?.Selected is int selected && state.Devices[selected] is { Loaded: true, Level: not null } d)
        {
            var name = new TextBox { Header = "Profile name", Text = _profileDraft, MaxLength = 50, PlaceholderText = "e.g. Evening listening" };
            name.TextChanged += (_, _) => _profileDraft = name.Text;
            _profilePage.Children.Add(Card(FlowStack(FlowTitle(d.Name), FlowNote($"{d.Level} · {d.Apps.Length} application groups. Refresh before saving to include recent changes."), name,
                FlowButton("Save displayed mix", async () =>
                {
                    string title = name.Text.Trim();
                    if (title.Length == 0) throw new InvalidOperationException("Enter a profile name.");
                    bool replace = profiles.Any(p => p.Name == title);
                    if (!await ConfirmAsync(replace ? "Replace saved mix?" : "Save this mix?",
                        $"{title} · {d.Name}\nStores output, levels, mute and app identifiers (including executable paths) in this preview's local profile.", replace ? "Replace" : "Save")) return;
                    var updated = await FlowAsync<Profile[]>(new { op = "save", revision = state.Revision, name = title, replace, consent = true });
                    if (_profileDraft.Trim() == title) _profileDraft = "";
                    ShowProfiles(state, updated);
                }, true))));
        }
        else if (state == null) _profilePage.Children.Add(FlowNote("Browsing saved mixes locally. Connect to review their original outputs or save a new mix."));
        else _profilePage.Children.Add(FlowNote("Select an output with readable levels to save a profile."));
        if (profiles.Length == 0) _profilePage.Children.Add(FlowNote("No mixes saved yet. Profiles stay on this PC."));
        foreach (var p in profiles)
        {
            string summary = $"{p.Output} · Master {p.Master}\n" + (p.Available
                ? $"{p.Matches.Length} of {p.Count} application groups available." : $"{p.Count} saved application groups.");
            string changes = string.Join("\n", p.Matches.Select(a => $"{a.Name}: {a.Level}"));
            var actions = FlowRow();
            if (state != null && p.Connected)
            {
                actions.Children.Add(FlowButton("Review & apply", () => ApplyProfileAsync(state, p.Name), true));
                actions.Children.Add(FlowButton("View mix", async () =>
                {
                    await LoadMixAsync(new { op = "viewProfile", revision = state.Revision, name = p.Name, consent = true });
                    GoTo(MixerPage);
                }));
            }
            actions.Children.Add(FlowButton("Remove", async () =>
            {
                if (!await ConfirmAsync("Remove saved mix?", $"{p.Name}\nCurrent Windows audio settings will not change.", "Remove")) return;
                var updated = await FlowAsync<Profile[]>(new { op = "remove", revision = state?.Revision, name = p.Name, consent = true });
                ShowProfiles(state, updated);
            }));
            _profilePage.Children.Add(Card(FlowStack(FlowTitle(p.Name), FlowNote(summary),
                FlowNote(p.Available ? changes.Length == 0 ? "Only the master is available." : changes : p.Connected
                    ? "Review the original output without changing the mix you’re inspecting."
                    : state == null ? "Not connected." : "Original output offline."), actions)));
        }
    }

    private async Task ApplyProfileAsync(Mix state, string name)
    {
        if (hostDialog || hostCheckingClose || hostClosing) return;
        var review = await CallAsync(new { op = "previewProfile", revision = state.Revision, name, consent = true });
        var plan = review.Deserialize<ProfileReview>(JsonSerializerOptions.Web)
            ?? throw new InvalidDataException("No profile preview received.");
        if (_mix != state || _flowPage != ProfilesPage || hostDialog || hostCheckingClose || hostClosing) return;
        hostDialog = true;
        try
        {
            var list = FlowStack(FlowTitle(plan.Output), FlowNote(plan.Id), FlowTitle("Master"), FlowNote($"{plan.Current} → {plan.Target}"),
                FlowNote($"{plan.Apps.Length} matching application groups · {plan.Unavailable} not open."));
            foreach (var app in plan.Apps)
            {
                list.Children.Add(FlowTitle(app.Name));
                list.Children.Add(FlowNote($"{app.Key}\n{app.Count} sessions{(app.Mixed ? " · mixed levels" : "")}\n{app.Current} → {app.Target}"));
            }
            var dialog = new ContentDialog
            {
                XamlRoot = Root.XamlRoot, RequestedTheme = Root.RequestedTheme, Title = $"Apply {name}?",
                Content = FlowStack(FlowNote("This may unmute or increase playback. Only this output and matching open apps change."),
                    new ScrollViewer { Content = list, MaxHeight = 285 }),
                PrimaryButtonText = "Apply to Windows", CloseButtonText = "Cancel", DefaultButton = ContentDialogButton.Close
            };
            if (await dialog.ShowAsync() != ContentDialogResult.Primary) return;
        }
        finally { hostDialog = false; }
        await LoadMixAsync(new { op = "applyProfile", revision = state.Revision, name, review, consent = true });
        Notify($"Applied {name} to {plan.Output} and matching open apps.", InfoBarSeverity.Success);
    }

    private void ShowPlayerPrompt()
    {
        _playerPage.Children.Clear();
        _playerPage.Children.Add(Card(FlowStack(FlowTitle("Control one player"),
            FlowNote("Read media shared with Windows across all outputs. Flow checks the exact session again before sending a command. Possible calls and unidentified players are read-only."),
            FlowButton("Show Windows players", async () =>
            {
                if (!await ConfirmAsync("Read player information?",
                    "Read titles, artists, app identifiers and available controls while this page is open. Listening history is never saved.", "Allow")) return;
                await ReadPlayersAsync();
            }, true))));
    }

    private async Task LeavePlayersAsync()
    {
        _mediaGeneration++;
        _playerOpen = false;
        _selectedPlayer = null;
        UpdateFlowTimer();
        ShowPlayerPrompt();
        await CallAsync(new { op = "leave" });
    }

    private async Task ReadPlayersAsync()
    {
        int generation = ++_mediaGeneration;
        _playerOpen = true;
        _selectedPlayer = null;
        _playerPage.Children.Clear();
        _playerPage.Children.Add(FlowNote("Reading supported Windows players…"));
        _playerPage.Children.Add(new ProgressBar { IsIndeterminate = true });
        try
        {
            var reply = await CallAsync(new { op = "players", consent = true });
            if (generation != _mediaGeneration) return;
            RenderPlayers(generation, reply);
            UpdateFlowTimer();
        }
        catch
        {
            if (generation == _mediaGeneration) await LeavePlayersAsync();
            throw;
        }
    }

    private Player? _selectedPlayer;
    private ulong _playerRevision;

    private void RenderPlayers(int generation, JsonElement reply)
    {
        var rows = reply.GetProperty("players").Deserialize<Player[]>(JsonSerializerOptions.Web) ?? [];
        _playerRevision = reply.GetProperty("revision").GetUInt64();
        ulong? previous = _selectedPlayer?.Id;
        _selectedPlayer = null;
        _playerPage.Children.Clear();
        _playerPage.Children.Add(FlowRow(FlowButton("Refresh", ReadPlayersAsync), FlowButton("Stop reading", LeavePlayersAsync)));
        if (previous != null && !rows.Any(r => r.Id == previous))
            Notify("The selected session ended. Select another player.", InfoBarSeverity.Warning);
        if (rows.Length == 0)
        {
            _playerPage.Children.Add(FlowNote("No supported sessions. Start playback in a compatible app. This list updates automatically."));
            return;
        }
        var list = new ListView { MaxHeight = 330, SelectionMode = ListViewSelectionMode.Single };
        AutomationProperties.SetName(list, "Windows player sessions");
        var detail = FlowStack(FlowNote("Select a player to see its available commands."));
        foreach (var row in rows)
            list.Items.Add(FlowStack(FlowTitle($"#{row.Id}  {(row.Title.Length == 0 ? "Untitled" : row.Title)}"),
                FlowNote($"{row.Status}  ·  {row.Source}  ·  {row.Artist}")));
        list.SelectionChanged += (_, _) =>
        {
            if (generation != _mediaGeneration) return;
            if (list.SelectedIndex < 0) { _selectedPlayer = null; return; }
            var row = _selectedPlayer = rows[list.SelectedIndex];
            detail.Children.Clear();
            detail.Children.Add(FlowTitle($"#{row.Id} · {row.Title}"));
            detail.Children.Add(FlowNote(string.Join(" · ", new[] { row.Source, row.Artist, row.Album, row.Subtitle, row.Status }.Where(s => s.Length > 0))));
            if (row.Blocked != null) detail.Children.Add(FlowNote(row.Blocked));
            var buttons = FlowRow();
            foreach (var command in row.Actions)
            {
                var action = FlowButton(command.Label, () => SendPlayerAsync(row, command, generation));
                action.IsEnabled = command.Enabled;
                buttons.Children.Add(action);
            }
            detail.Children.Add(buttons);
        };
        _playerPage.Children.Add(Card(detail));
        _playerPage.Children.Add(list);
        if (previous != null) list.SelectedIndex = Array.FindIndex(rows, row => row.Id == previous);
    }

    private async Task SendPlayerAsync(Player row, Transport command, int generation)
    {
        if (_selectedPlayer != row || generation != _mediaGeneration || !command.Enabled) return;
        ulong revision = _playerRevision;
        if (!await ConfirmAsync($"{command.Label} selected player?",
            $"Session #{row.Id} · {row.Source}\n{row.Title}\n{row.Artist}\nCheck that this is not a call.", command.Label)) return;
        if (generation != _mediaGeneration || _playerRevision != revision || _selectedPlayer != row) return;
        try
        {
            var response = await CallAsync(new { op = "send", revision, id = row.Id, label = command.Label, consent = true });
            if (_mediaGeneration == generation) Notify(response.GetString() ?? "Command sent.", InfoBarSeverity.Success);
        }
        catch
        {
            if (generation == _mediaGeneration) await LeavePlayersAsync();
            throw;
        }
    }
}
