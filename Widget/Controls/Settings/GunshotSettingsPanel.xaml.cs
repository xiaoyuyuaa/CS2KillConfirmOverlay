using System;
using System.Collections.Generic;
using System.Globalization;
using System.Threading;
using System.Threading.Tasks;
using KillConfirmGameBar.Controls.GameStyles;
using KillConfirmGameBar.Services;
using Windows.Data.Json;
using Windows.Storage;
using Windows.Storage.Streams;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.Web.Http;

namespace KillConfirmGameBar.Controls.Settings
{
    public sealed partial class GunshotSettingsPanel : UserControl
    {
        private static readonly Uri SettingsUri = new Uri("http://127.0.0.1:10087/gun-sound/settings");
        private static readonly Uri TestUri = new Uri("http://127.0.0.1:10087/gun-sound/test");
        private static readonly string[] GroupOrder =
        {
            "pistol", "smg", "rifle", "sniper", "shotgun", "machine_gun", "special"
        };

        private sealed class WeaponRow
        {
            public string Id;
            public Grid Root;
            public TextBlock NameText;
            public ComboBox StyleBox;
            public Button PreviewButton;
        }

        private readonly SemaphoreSlim _saveLock = new SemaphoreSlim(1, 1);
        private readonly List<WeaponRow> _rows = new List<WeaponRow>();
        private readonly Dictionary<string, string> _weaponStyles = new Dictionary<string, string>(StringComparer.Ordinal);
        private bool _suppress;
        private bool _loaded;
        private bool _hasAnyStyles;
        private bool _enabled;
        private double _duckRatio = 0.18;
        private int _duckReleaseMs = 120;
        private JsonArray _profiles = new JsonArray();
        private JsonObject _styles = new JsonObject();
        private string _statusKey;

        public GunshotSettingsPanel()
        {
            InitializeComponent();
            Loaded += OnLoaded;
            ApplyLanguage();
        }

        private async void OnLoaded(object sender, RoutedEventArgs e)
        {
            ApplyTheme(GameThemePalette.Current);
            ApplyLanguage();
            await LoadAsync();
        }

        internal void ApplyLanguage()
        {
            TitleText.Text = LocalizationManager.Text("GunshotTitle");
            DescriptionText.Text = LocalizationManager.Text("GunshotDescription");
            EnabledLabel.Text = LocalizationManager.Text("GunshotEnabledLabel");
            EnabledHint.Text = LocalizationManager.Text("GunshotEnabledHint");
            EnabledToggle.OffContent = LocalizationManager.Text("Off");
            EnabledToggle.OnContent = LocalizationManager.Text("On");
            OriginalMixLabel.Text = LocalizationManager.Text("GunshotOriginalMixLabel");
            OriginalMixHint.Text = LocalizationManager.Text("GunshotOriginalMixHint");
            ReleaseLabel.Text = LocalizationManager.Text("GunshotReleaseLabel");
            ReleaseHint.Text = LocalizationManager.Text("GunshotReleaseHint");
            OpenFolderButton.Content = LocalizationManager.Text("GunshotOpenFolder");
            RefreshButton.Content = LocalizationManager.Text("GunshotRefresh");
            FolderHintText.Text = LocalizationManager.Text("GunshotFolderHint");
            WeaponsHeader.Text = LocalizationManager.Text("GunshotWeaponsHeader");
            StyleColumnHeader.Text = LocalizationManager.Text("GunshotStyleColumn");
            if (_loaded)
            {
                BuildWeaponRows();
            }
            ApplyStatusLanguage();
        }

        internal void ApplyTheme(GameThemePalette theme)
        {
            if (theme == null)
            {
                return;
            }

            Card.Background = new SolidColorBrush(theme.SubtleField);
            Card.BorderBrush = new SolidColorBrush(theme.SoftBorder);
            TitleText.Foreground = new SolidColorBrush(theme.Text);
            DescriptionText.Foreground = new SolidColorBrush(theme.MutedText);
            EnabledLabel.Foreground = new SolidColorBrush(theme.Text);
            EnabledHint.Foreground = new SolidColorBrush(theme.MutedText);
            OriginalMixLabel.Foreground = new SolidColorBrush(theme.Text);
            OriginalMixHint.Foreground = new SolidColorBrush(theme.MutedText);
            ReleaseLabel.Foreground = new SolidColorBrush(theme.Text);
            ReleaseHint.Foreground = new SolidColorBrush(theme.MutedText);
            WeaponsHeader.Foreground = new SolidColorBrush(theme.Text);
            StyleColumnHeader.Foreground = new SolidColorBrush(theme.MutedText);
            FolderHintText.Foreground = new SolidColorBrush(theme.MutedText);
            StatusText.Foreground = new SolidColorBrush(theme.MutedText);
            ApplyButtonTheme(OpenFolderButton, theme, false);
            ApplyButtonTheme(RefreshButton, theme, false);
            foreach (WeaponRow row in _rows)
            {
                if (row.NameText != null)
                {
                    row.NameText.Foreground = new SolidColorBrush(theme.Text);
                }
                ApplyButtonTheme(row.PreviewButton, theme, false);
            }
            AdvancedEffectsPanelSupport.ApplySoftenedTree(this, theme);
        }

        private static void ApplyButtonTheme(Button button, GameThemePalette theme, bool primary)
        {
            if (button == null)
            {
                return;
            }
            button.Background = new SolidColorBrush(primary ? theme.AccentSoft : theme.Panel);
            button.BorderBrush = new SolidColorBrush(theme.SoftBorder);
            button.Foreground = new SolidColorBrush(primary ? theme.AccentText : theme.Text);
            button.CornerRadius = new CornerRadius(14);
        }

        private void SetStatus(string key)
        {
            _statusKey = key;
            ApplyStatusLanguage();
        }

        private void ApplyStatusLanguage()
        {
            StatusText.Text = string.IsNullOrEmpty(_statusKey)
                ? string.Empty
                : LocalizationManager.Text(_statusKey);
        }

        private async Task LoadAsync()
        {
            try
            {
                using (HttpClient client = await LocalServiceAuth.CreateHttpClientAsync())
                using (HttpResponseMessage response = await client.GetAsync(SettingsUri))
                {
                    response.EnsureSuccessStatusCode();
                    JsonObject json = JsonObject.Parse(await response.Content.ReadAsStringAsync());
                    JsonObject settings = json.GetNamedObject("settings", new JsonObject());
                    _styles = json.GetNamedObject("styles", new JsonObject());
                    _profiles = json.GetNamedArray("profiles", new JsonArray());
                    bool duckingAvailable = json.GetNamedBoolean("ducking_available", false);

                    _enabled = settings.GetNamedBoolean("enabled", false);
                    _duckRatio = settings.GetNamedNumber("duck_ratio", 0.18);
                    _duckReleaseMs = (int)Math.Round(settings.GetNamedNumber("duck_release_ms", 120));
                    _weaponStyles.Clear();
                    JsonObject weaponStyles = settings.GetNamedObject("weapon_styles", new JsonObject());
                    foreach (KeyValuePair<string, IJsonValue> pair in weaponStyles)
                    {
                        if (pair.Value.ValueType == JsonValueType.String)
                        {
                            _weaponStyles[pair.Key] = pair.Value.GetString();
                        }
                    }

                    _loaded = true;
                    _suppress = true;
                    EnabledToggle.IsEnabled = true;
                    OriginalMixSelector.IsEnabled = true;
                    ReleaseSelector.IsEnabled = true;
                    EnabledToggle.IsOn = _enabled;
                    SelectNumericItem(OriginalMixSelector, _duckRatio);
                    SelectNumericItem(ReleaseSelector, _duckReleaseMs);
                    _suppress = false;

                    _hasAnyStyles = HasAnyStyles();
                    BuildWeaponRows();
                    if (!_hasAnyStyles)
                    {
                        SetStatus("GunshotNoAssets");
                    }
                    else if (!duckingAvailable)
                    {
                        SetStatus("GunshotNoDuck");
                    }
                    else
                    {
                        SetStatus(string.Empty);
                    }
                }
            }
            catch (Exception ex)
            {
                App.Log("Failed to load gunshot settings: " + ex);
                _loaded = false;
                _hasAnyStyles = false;
                _profiles = new JsonArray();
                _styles = new JsonObject();
                _rows.Clear();
                WeaponRowsPanel.Children.Clear();
                WeaponScroll.Visibility = Visibility.Collapsed;
                WeaponsHeader.Visibility = Visibility.Collapsed;
                StyleColumnHeader.Visibility = Visibility.Collapsed;
                EnabledToggle.IsEnabled = false;
                OriginalMixSelector.IsEnabled = false;
                ReleaseSelector.IsEnabled = false;
                SetStatus("GunshotServiceUnavailable");
            }
        }

        private bool HasAnyStyles()
        {
            foreach (IJsonValue profileValue in _profiles)
            {
                if (profileValue.ValueType != JsonValueType.Object)
                {
                    continue;
                }
                string id = profileValue.GetObject().GetNamedString("id", string.Empty);
                if (string.IsNullOrEmpty(id))
                {
                    continue;
                }
                JsonArray styles = _styles.GetNamedArray(id, new JsonArray());
                if (styles.Count > 0)
                {
                    return true;
                }
            }
            return false;
        }

        private void BuildWeaponRows()
        {
            _suppress = true;
            WeaponRowsPanel.Children.Clear();
            _rows.Clear();
            if (!_loaded || !_hasAnyStyles)
            {
                WeaponScroll.Visibility = Visibility.Collapsed;
                WeaponsHeader.Visibility = Visibility.Collapsed;
                StyleColumnHeader.Visibility = Visibility.Collapsed;
                _suppress = false;
                return;
            }

            WeaponScroll.Visibility = Visibility.Visible;
            WeaponsHeader.Visibility = Visibility.Visible;
            StyleColumnHeader.Visibility = Visibility.Visible;
            GameThemePalette theme = GameThemePalette.Current;

            foreach (string group in GroupOrder)
            {
                bool addedGroupHeader = false;
                foreach (IJsonValue profileValue in _profiles)
                {
                    if (profileValue.ValueType != JsonValueType.Object)
                    {
                        continue;
                    }
                    JsonObject profile = profileValue.GetObject();
                    if (!string.Equals(profile.GetNamedString("group", string.Empty), group, StringComparison.Ordinal))
                    {
                        continue;
                    }
                    if (!addedGroupHeader)
                    {
                        WeaponRowsPanel.Children.Add(CreateGroupHeader(group, theme));
                        addedGroupHeader = true;
                    }
                    WeaponRow row = CreateWeaponRow(profile, theme);
                    _rows.Add(row);
                    WeaponRowsPanel.Children.Add(row.Root);
                }
            }
            _suppress = false;
            ApplyTheme(theme);
        }

        private TextBlock CreateGroupHeader(string group, GameThemePalette theme)
        {
            return new TextBlock
            {
                Text = GroupLabel(group),
                FontSize = 11,
                FontWeight = Windows.UI.Text.FontWeights.SemiBold,
                Foreground = new SolidColorBrush(theme.MutedText),
                Margin = new Thickness(0, 6, 0, 0)
            };
        }

        private static string GroupLabel(string group)
        {
            switch (group)
            {
                case "pistol": return LocalizationManager.Text("GunshotGroupPistol");
                case "smg": return LocalizationManager.Text("GunshotGroupSmg");
                case "rifle": return LocalizationManager.Text("GunshotGroupRifle");
                case "sniper": return LocalizationManager.Text("GunshotGroupSniper");
                case "shotgun": return LocalizationManager.Text("GunshotGroupShotgun");
                case "machine_gun": return LocalizationManager.Text("GunshotGroupMachineGun");
                case "special": return LocalizationManager.Text("GunshotGroupSpecial");
                default: return group;
            }
        }

        private WeaponRow CreateWeaponRow(JsonObject profile, GameThemePalette theme)
        {
            string id = profile.GetNamedString("id", string.Empty);
            string displayName = profile.GetNamedString("display_name", id);
            Grid grid = new Grid { ColumnSpacing = 6 };
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(150) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            TextBlock nameText = new TextBlock
            {
                Text = displayName,
                FontSize = 12,
                VerticalAlignment = VerticalAlignment.Center,
                Foreground = new SolidColorBrush(theme.Text),
                TextTrimming = TextTrimming.CharacterEllipsis
            };
            Grid.SetColumn(nameText, 0);

            ComboBox styleBox = new ComboBox
            {
                Tag = id,
                MinWidth = 140,
                Height = 32,
                FontSize = 11,
                HorizontalAlignment = HorizontalAlignment.Stretch,
                VerticalAlignment = VerticalAlignment.Center
            };
            Grid.SetColumn(styleBox, 1);

            Button previewButton = new Button
            {
                Tag = id,
                Content = LocalizationManager.Text("GunshotPreview"),
                FontSize = 11,
                Padding = new Thickness(8, 4, 8, 4),
                MinWidth = 44,
                VerticalAlignment = VerticalAlignment.Center
            };
            Grid.SetColumn(previewButton, 2);
            ApplyButtonTheme(previewButton, theme, false);
            previewButton.Click += OnPreviewClick;

            styleBox.Items.Add(new ComboBoxItem
            {
                Content = LocalizationManager.Text("GunshotDisabled"),
                Tag = "0"
            });
            JsonArray styles = _styles.GetNamedArray(id, new JsonArray());
            bool foundSelected = false;
            string selected = string.Empty;
            _weaponStyles.TryGetValue(id, out selected);
            foreach (IJsonValue styleValue in styles)
            {
                if (styleValue.ValueType != JsonValueType.String)
                {
                    continue;
                }
                string style = styleValue.GetString();
                styleBox.Items.Add(new ComboBoxItem { Content = style, Tag = style });
                if (!string.IsNullOrEmpty(selected) && string.Equals(style, selected, StringComparison.Ordinal))
                {
                    foundSelected = true;
                }
            }
            if (!string.IsNullOrEmpty(selected) && !foundSelected)
            {
                styleBox.Items.Add(new ComboBoxItem
                {
                    Content = selected + " (" + LocalizationManager.Text("GunshotMissing") + ")",
                    Tag = selected
                });
                foundSelected = true;
            }
            if (foundSelected)
            {
                SelectItemByTag(styleBox, selected);
            }
            else
            {
                styleBox.SelectedIndex = 0;
            }
            styleBox.SelectionChanged += OnWeaponStyleChanged;

            grid.Children.Add(nameText);
            grid.Children.Add(styleBox);
            grid.Children.Add(previewButton);

            WeaponRow row = new WeaponRow
            {
                Id = id,
                Root = grid,
                NameText = nameText,
                StyleBox = styleBox,
                PreviewButton = previewButton
            };
            UpdatePreviewButton(row);
            return row;
        }

        private static void SelectItemByTag(ComboBox box, string tag)
        {
            foreach (object entry in box.Items)
            {
                ComboBoxItem item = entry as ComboBoxItem;
                if (item != null && string.Equals(item.Tag as string, tag, StringComparison.Ordinal))
                {
                    box.SelectedItem = item;
                    return;
                }
            }
            box.SelectedIndex = 0;
        }

        private static void SelectNumericItem(ComboBox box, double target)
        {
            foreach (object entry in box.Items)
            {
                ComboBoxItem item = entry as ComboBoxItem;
                if (item == null || !(item.Tag is string))
                {
                    continue;
                }
                double value;
                if (double.TryParse((string)item.Tag, NumberStyles.Float, CultureInfo.InvariantCulture, out value)
                    && Math.Abs(value - target) < 0.0005)
                {
                    box.SelectedItem = item;
                    return;
                }
            }
            box.SelectedIndex = 0;
        }

        private void UpdatePreviewButton(WeaponRow row)
        {
            if (row == null || row.PreviewButton == null)
            {
                return;
            }
            string style;
            bool hasStyle = _weaponStyles.TryGetValue(row.Id, out style) && !string.IsNullOrEmpty(style);
            row.PreviewButton.IsEnabled = _loaded && hasStyle;
        }

        private async void OnEnabledToggled(object sender, RoutedEventArgs e)
        {
            if (_suppress || !_loaded)
            {
                return;
            }
            _enabled = EnabledToggle.IsOn;
            await SaveAsync();
        }

        private async void OnOriginalMixSelectionChanged(object sender, SelectionChangedEventArgs e)
        {
            if (_suppress || !_loaded)
            {
                return;
            }
            ComboBoxItem item = OriginalMixSelector.SelectedItem as ComboBoxItem;
            double ratio;
            if (item != null && item.Tag is string
                && double.TryParse((string)item.Tag, NumberStyles.Float, CultureInfo.InvariantCulture, out ratio))
            {
                _duckRatio = Math.Max(0.0, Math.Min(1.0, ratio));
                await SaveAsync();
            }
        }

        private async void OnReleaseSelectionChanged(object sender, SelectionChangedEventArgs e)
        {
            if (_suppress || !_loaded)
            {
                return;
            }
            ComboBoxItem item = ReleaseSelector.SelectedItem as ComboBoxItem;
            int releaseMs;
            if (item != null && item.Tag is string
                && int.TryParse((string)item.Tag, NumberStyles.Integer, CultureInfo.InvariantCulture, out releaseMs))
            {
                _duckReleaseMs = Math.Max(0, Math.Min(2000, releaseMs));
                await SaveAsync();
            }
        }

        private async void OnWeaponStyleChanged(object sender, SelectionChangedEventArgs e)
        {
            if (_suppress || !_loaded)
            {
                return;
            }
            ComboBox box = sender as ComboBox;
            if (box == null || !(box.Tag is string))
            {
                return;
            }
            string gun = (string)box.Tag;
            ComboBoxItem item = box.SelectedItem as ComboBoxItem;
            string style = item == null ? "0" : (item.Tag as string ?? "0");
            if (style == "0")
            {
                _weaponStyles.Remove(gun);
            }
            else
            {
                _weaponStyles[gun] = style;
            }
            WeaponRow row = null;
            foreach (WeaponRow candidate in _rows)
            {
                if (string.Equals(candidate.Id, gun, StringComparison.Ordinal))
                {
                    row = candidate;
                    break;
                }
            }
            UpdatePreviewButton(row);
            await SaveAsync();
        }

        private JsonObject BuildSettingsPayload()
        {
            JsonObject styles = new JsonObject();
            foreach (KeyValuePair<string, string> pair in _weaponStyles)
            {
                styles.SetNamedValue(pair.Key, JsonValue.CreateStringValue(pair.Value));
            }
            JsonObject payload = new JsonObject();
            payload.SetNamedValue("enabled", JsonValue.CreateBooleanValue(_enabled));
            payload.SetNamedValue("duck_ratio", JsonValue.CreateNumberValue(_duckRatio));
            payload.SetNamedValue("duck_release_ms", JsonValue.CreateNumberValue(_duckReleaseMs));
            payload.SetNamedValue("weapon_styles", styles);
            return payload;
        }

        private async Task SaveAsync()
        {
            await _saveLock.WaitAsync();
            try
            {
                string payload = BuildSettingsPayload().Stringify();
                using (HttpClient client = await LocalServiceAuth.CreateHttpClientAsync())
                using (HttpStringContent content = new HttpStringContent(
                    payload, UnicodeEncoding.Utf8, "application/json"))
                using (HttpResponseMessage response = await client.PostAsync(SettingsUri, content))
                {
                    response.EnsureSuccessStatusCode();
                }
                SetStatus("GunshotSaved");
            }
            catch (Exception ex)
            {
                App.Log("Failed to save gunshot settings: " + ex);
                SetStatus("GunshotSyncFailed");
            }
            finally
            {
                _saveLock.Release();
            }
        }

        private async void OnPreviewClick(object sender, RoutedEventArgs e)
        {
            Button button = sender as Button;
            if (button == null || !(button.Tag is string))
            {
                return;
            }
            string gun = (string)button.Tag;
            string style;
            if (!_weaponStyles.TryGetValue(gun, out style) || string.IsNullOrEmpty(style))
            {
                return;
            }
            button.IsEnabled = false;
            try
            {
                JsonObject request = new JsonObject();
                request.SetNamedValue("weapon", JsonValue.CreateStringValue(gun));
                request.SetNamedValue("style", JsonValue.CreateStringValue(style));
                using (HttpClient client = await LocalServiceAuth.CreateHttpClientAsync())
                using (HttpStringContent content = new HttpStringContent(
                    request.Stringify(), UnicodeEncoding.Utf8, "application/json"))
                using (HttpResponseMessage response = await client.PostAsync(TestUri, content))
                {
                    response.EnsureSuccessStatusCode();
                }
                SetStatus("GunshotPreviewStarted");
            }
            catch (Exception ex)
            {
                App.Log("Failed to preview gunshot sound: " + ex);
                SetStatus("GunshotPreviewFailed");
            }
            finally
            {
                WeaponRow row = null;
                foreach (WeaponRow candidate in _rows)
                {
                    if (string.Equals(candidate.Id, gun, StringComparison.Ordinal))
                    {
                        row = candidate;
                        break;
                    }
                }
                UpdatePreviewButton(row);
            }
        }

        private async void OnOpenFolderClick(object sender, RoutedEventArgs e)
        {
            try
            {
                StorageFolder local = ApplicationData.Current.LocalFolder;
                StorageFolder folder = await local.CreateFolderAsync("GunSounds", CreationCollisionOption.OpenIfExists);
                bool launched = await Windows.System.Launcher.LaunchFolderAsync(folder);
                if (!launched)
                {
                    SetStatus("GunshotOpenFolderFailed");
                }
            }
            catch (Exception ex)
            {
                App.Log("Failed to open gunshot folder: " + ex);
                SetStatus("GunshotOpenFolderFailed");
            }
        }

        private async void OnRefreshClick(object sender, RoutedEventArgs e)
        {
            await LoadAsync();
        }
    }
}
