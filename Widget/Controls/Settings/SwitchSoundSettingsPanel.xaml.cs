using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using KillConfirmGameBar.Controls.GameStyles;
using KillConfirmGameBar.Services;
using Windows.Data.Json;
using Windows.Storage;
using Windows.Storage.Pickers;
using Windows.Storage.Streams;
using Windows.UI.Xaml;
using Windows.UI.Xaml.Controls;
using Windows.UI.Xaml.Media;
using Windows.Web.Http;

namespace KillConfirmGameBar.Controls.Settings
{
    public sealed partial class SwitchSoundSettingsPanel : UserControl
    {
        private static readonly Uri SettingsUri = new Uri("http://127.0.0.1:10087/switch-sound/settings");
        private static readonly Uri TestUri = new Uri("http://127.0.0.1:10087/switch-sound/test");
        private static readonly Uri CaptureUri = new Uri("http://127.0.0.1:10087/switch-sound/capture-key");
        private static readonly Uri ImportCfgUri = new Uri("http://127.0.0.1:10087/switch-sound/import-cfg");

        private readonly SemaphoreSlim _saveLock = new SemaphoreSlim(1, 1);
        private readonly Dictionary<string, List<string>> _styles =
            new Dictionary<string, List<string>>(StringComparer.OrdinalIgnoreCase);
        private bool _suppress;
        private bool _loaded;
        private bool _enabled;
        private string _style = string.Empty;
        private bool _handSwitchEnabled = true;
        private int _handSwitchKey = 72;
        private readonly List<int> _handSwitchKeys = new List<int>();
        private bool _capturingKey;
        private string _statusKey;

        public SwitchSoundSettingsPanel()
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
            TitleText.Text = LocalizationManager.Text("SwitchSoundTitle");
            DescriptionText.Text = LocalizationManager.Text("SwitchSoundDescription");
            EnabledLabel.Text = LocalizationManager.Text("SwitchSoundEnabledLabel");
            EnabledHint.Text = LocalizationManager.Text("SwitchSoundEnabledHint");
            EnabledToggle.OffContent = LocalizationManager.Text("Off");
            EnabledToggle.OnContent = LocalizationManager.Text("On");
            StyleLabel.Text = LocalizationManager.Text("SwitchSoundStyleLabel");
            StyleHint.Text = LocalizationManager.Text("SwitchSoundStyleHint");
            HandSwitchLabel.Text = LocalizationManager.Text("SwitchSoundHandLabel");
            HandSwitchHint.Text = LocalizationManager.Text("SwitchSoundHandHint");
            HandSwitchToggle.OffContent = LocalizationManager.Text("Off");
            HandSwitchToggle.OnContent = LocalizationManager.Text("On");
            ImportCfgButton.Content = LocalizationManager.Text("SwitchSoundImportCfg");
            AutoCfgButton.Content = LocalizationManager.Text("SwitchSoundAutoCfg");
            UpdateHandSwitchKeyButton();
            PreviewTargetLabel.Text = LocalizationManager.Text("SwitchSoundPreviewTargetLabel");
            PreviewButton.Content = LocalizationManager.Text("SwitchSoundPreview");
            OpenFolderButton.Content = LocalizationManager.Text("SwitchSoundOpenFolder");
            RefreshButton.Content = LocalizationManager.Text("SwitchSoundRefresh");
            FolderHintText.Text = LocalizationManager.Text("SwitchSoundFolderHint");
            if (_loaded)
            {
                PopulateStyleSelector();
            }
            else if (StyleSelector.Items.Count > 0)
            {
                ComboBoxItem first = StyleSelector.Items[0] as ComboBoxItem;
                if (first != null)
                {
                    first.Content = LocalizationManager.Text("GunshotDisabled");
                }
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
            StyleLabel.Foreground = new SolidColorBrush(theme.Text);
            StyleHint.Foreground = new SolidColorBrush(theme.MutedText);
            HandSwitchLabel.Foreground = new SolidColorBrush(theme.Text);
            HandSwitchHint.Foreground = new SolidColorBrush(theme.MutedText);
            PreviewTargetLabel.Foreground = new SolidColorBrush(theme.Text);
            FolderHintText.Foreground = new SolidColorBrush(theme.MutedText);
            StatusText.Foreground = new SolidColorBrush(theme.MutedText);
            ApplyButtonTheme(OpenFolderButton, theme);
            ApplyButtonTheme(RefreshButton, theme);
            ApplyButtonTheme(PreviewButton, theme);
            ApplyButtonTheme(HandSwitchKeyButton, theme);
            ApplyButtonTheme(ImportCfgButton, theme);
            ApplyButtonTheme(AutoCfgButton, theme);
            AdvancedEffectsPanelSupport.ApplySoftenedTree(this, theme);
        }

        private static void ApplyButtonTheme(Button button, GameThemePalette theme)
        {
            if (button == null)
            {
                return;
            }
            button.Background = new SolidColorBrush(theme.Panel);
            button.BorderBrush = new SolidColorBrush(theme.SoftBorder);
            button.Foreground = new SolidColorBrush(theme.Text);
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

        private void RefreshStatus(bool saved)
        {
            if (!_loaded)
            {
                return;
            }
            if (_styles.Count == 0)
            {
                SetStatus("SwitchSoundNoAssets");
            }
            else if (!string.IsNullOrEmpty(_style) && !_styles.ContainsKey(_style))
            {
                SetStatus("SwitchSoundStyleMissing");
            }
            else if (_enabled && string.IsNullOrEmpty(_style))
            {
                SetStatus("SwitchSoundSelectStyle");
            }
            else
            {
                SetStatus(saved ? "SwitchSoundSaved" : string.Empty);
            }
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
                    _enabled = settings.GetNamedBoolean("enabled", false);
                    _style = settings.GetNamedString("style", string.Empty);
                    _handSwitchEnabled = settings.GetNamedBoolean("hand_switch_enabled", true);
                    _handSwitchKey = (int)Math.Round(settings.GetNamedNumber("hand_switch_key", 72));
                    ReadHandSwitchKeys(settings);
                    _styles.Clear();
                    JsonObject styles = json.GetNamedObject("styles", new JsonObject());
                    foreach (KeyValuePair<string, IJsonValue> pair in styles)
                    {
                        if (pair.Value.ValueType != JsonValueType.Array)
                        {
                            continue;
                        }
                        List<string> weapons = new List<string>();
                        foreach (IJsonValue weapon in pair.Value.GetArray())
                        {
                            if (weapon.ValueType == JsonValueType.String)
                            {
                                weapons.Add(weapon.GetString());
                            }
                        }
                        _styles[pair.Key] = weapons;
                    }

                    _loaded = true;
                    _suppress = true;
                    EnabledToggle.IsEnabled = true;
                    EnabledToggle.IsOn = _enabled;
                    HandSwitchToggle.IsEnabled = true;
                    HandSwitchKeyButton.IsEnabled = true;
                    ImportCfgButton.IsEnabled = true;
                    AutoCfgButton.IsEnabled = true;
                    HandSwitchToggle.IsOn = _handSwitchEnabled;
                    UpdateHandSwitchKeyButton();
                    PopulateStyleSelector();
                    _suppress = false;
                    RefreshStatus(false);
                }
            }
            catch (Exception ex)
            {
                App.Log("Failed to load switch sound settings: " + ex);
                _loaded = false;
                _styles.Clear();
                _suppress = true;
                EnabledToggle.IsEnabled = false;
                HandSwitchToggle.IsEnabled = false;
                HandSwitchKeyButton.IsEnabled = false;
                ImportCfgButton.IsEnabled = false;
                AutoCfgButton.IsEnabled = false;
                StyleSelector.Items.Clear();
                StyleSelector.IsEnabled = false;
                PreviewWeaponSelector.Items.Clear();
                PreviewWeaponSelector.IsEnabled = false;
                PreviewButton.IsEnabled = false;
                _suppress = false;
                SetStatus("SwitchSoundServiceUnavailable");
            }
        }

        private void PopulateStyleSelector()
        {
            _suppress = true;
            StyleSelector.Items.Clear();
            StyleSelector.Items.Add(new ComboBoxItem
            {
                Content = LocalizationManager.Text("GunshotDisabled"),
                Tag = "0"
            });
            List<string> styleNames = new List<string>(_styles.Keys);
            styleNames.Sort(StringComparer.OrdinalIgnoreCase);
            foreach (string style in styleNames)
            {
                StyleSelector.Items.Add(new ComboBoxItem { Content = style, Tag = style });
            }
            if (!string.IsNullOrEmpty(_style) && !_styles.ContainsKey(_style))
            {
                StyleSelector.Items.Add(new ComboBoxItem
                {
                    Content = _style + " (" + LocalizationManager.Text("GunshotMissing") + ")",
                    Tag = _style
                });
            }
            SelectItemByTag(StyleSelector, string.IsNullOrEmpty(_style) ? "0" : _style);
            StyleSelector.IsEnabled = _loaded && StyleSelector.Items.Count > 1;
            _suppress = false;
            PopulatePreviewWeapons();
        }

        private void PopulatePreviewWeapons()
        {
            _suppress = true;
            PreviewWeaponSelector.Items.Clear();
            List<string> weapons = new List<string>();
            if (!string.IsNullOrEmpty(_style) && _styles.ContainsKey(_style))
            {
                foreach (string weapon in _styles[_style])
                {
                    if (string.Equals(weapon, "common", StringComparison.OrdinalIgnoreCase))
                    {
                        weapons.Insert(0, weapon);
                    }
                    else
                    {
                        weapons.Add(weapon);
                    }
                }
            }
            foreach (string weapon in weapons)
            {
                PreviewWeaponSelector.Items.Add(new ComboBoxItem { Content = weapon, Tag = weapon });
            }
            if (PreviewWeaponSelector.Items.Count > 0)
            {
                PreviewWeaponSelector.SelectedIndex = 0;
            }
            PreviewWeaponSelector.IsEnabled = _loaded && PreviewWeaponSelector.Items.Count > 0;
            _suppress = false;
            UpdatePreviewButton();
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

        private void UpdatePreviewButton()
        {
            PreviewButton.IsEnabled = _loaded
                && !string.IsNullOrEmpty(_style)
                && PreviewWeaponSelector.SelectedItem is ComboBoxItem;
        }

        private async void OnEnabledToggled(object sender, RoutedEventArgs e)
        {
            if (_suppress || !_loaded)
            {
                return;
            }
            _enabled = EnabledToggle.IsOn;
            if (_enabled && string.IsNullOrEmpty(_style) && StyleSelector.Items.Count > 1)
            {
                _suppress = true;
                StyleSelector.SelectedIndex = 1;
                _suppress = false;
                ComboBoxItem item = StyleSelector.SelectedItem as ComboBoxItem;
                if (item != null && item.Tag is string)
                {
                    _style = (string)item.Tag;
                }
                PopulatePreviewWeapons();
            }
            await SaveAsync();
        }

        private async void OnStyleSelectionChanged(object sender, SelectionChangedEventArgs e)
        {
            if (_suppress || !_loaded)
            {
                return;
            }
            ComboBoxItem item = StyleSelector.SelectedItem as ComboBoxItem;
            string tag = item == null ? "0" : (item.Tag as string ?? "0");
            _style = tag == "0" ? string.Empty : tag;
            PopulatePreviewWeapons();
            await SaveAsync();
        }

        private void OnPreviewWeaponSelectionChanged(object sender, SelectionChangedEventArgs e)
        {
            if (_suppress || !_loaded)
            {
                return;
            }
            UpdatePreviewButton();
        }

        private void ReadHandSwitchKeys(JsonObject settings)
        {
            _handSwitchKeys.Clear();
            JsonArray keys = settings.GetNamedArray("hand_switch_keys", new JsonArray());
            foreach (IJsonValue value in keys)
            {
                if (value.ValueType != JsonValueType.Number)
                {
                    continue;
                }
                int key = (int)Math.Round(value.GetNumber());
                if (key > 0 && key <= 254 && !_handSwitchKeys.Contains(key))
                {
                    _handSwitchKeys.Add(key);
                }
            }
        }

        private List<int> EffectiveHandSwitchKeys()
        {
            if (_handSwitchKeys.Count > 0)
            {
                return new List<int>(_handSwitchKeys);
            }
            if (_handSwitchKey > 0)
            {
                return new List<int> { _handSwitchKey };
            }
            return new List<int>();
        }

        private void UpdateHandSwitchKeyButton()
        {
            if (HandSwitchKeyButton == null)
            {
                return;
            }
            if (_capturingKey)
            {
                HandSwitchKeyButton.Content = LocalizationManager.Text("SwitchSoundPressKey");
                ToolTipService.SetToolTip(HandSwitchKeyButton, null);
                return;
            }
            List<int> keys = EffectiveHandSwitchKeys();
            List<string> names = new List<string>();
            foreach (int key in keys)
            {
                names.Add(FormatVirtualKey(key));
            }
            string full = names.Count == 0 ? "-" : string.Join(", ", names);
            if (names.Count > 3)
            {
                HandSwitchKeyButton.Content =
                    string.Join(", ", names.GetRange(0, 3)) + " +" + (names.Count - 3);
            }
            else
            {
                HandSwitchKeyButton.Content = full;
            }
            ToolTipService.SetToolTip(HandSwitchKeyButton, full);
        }

        private static string FormatVirtualKey(int vk)
        {
            if (vk == 0)
            {
                return "-";
            }
            if (vk == 5)
            {
                return "Mouse4";
            }
            if (vk == 6)
            {
                return "Mouse5";
            }
            if ((vk >= 0x41 && vk <= 0x5A) || (vk >= 0x30 && vk <= 0x39))
            {
                return ((char)vk).ToString();
            }
            if (vk >= 0x70 && vk <= 0x87)
            {
                return "F" + (vk - 0x6F).ToString();
            }
            if (vk == 0x20) return "Space";
            if (vk == 0x09) return "Tab";
            if (vk == 0x0D) return "Enter";
            if (vk == 0x08) return "Backspace";
            if (vk == 0x1B) return "Esc";
            if (vk == 0x25) return "Left";
            if (vk == 0x26) return "Up";
            if (vk == 0x27) return "Right";
            if (vk == 0x28) return "Down";
            if (vk == 0x10) return LocalizationManager.Text("VkShift");
            if (vk == 0x11) return LocalizationManager.Text("VkCtrl");
            if (vk == 0x12) return LocalizationManager.Text("VkAlt");
            if (vk == 0x5B) return LocalizationManager.Text("VkLeftWin");
            if (vk == 0x5C) return LocalizationManager.Text("VkRightWin");
            if (vk == 0xA0) return LocalizationManager.Text("VkLeftShift");
            if (vk == 0xA1) return LocalizationManager.Text("VkRightShift");
            if (vk == 0xA2) return LocalizationManager.Text("VkLeftCtrl");
            if (vk == 0xA3) return LocalizationManager.Text("VkRightCtrl");
            if (vk == 0xA4) return LocalizationManager.Text("VkLeftAlt");
            if (vk == 0xA5) return LocalizationManager.Text("VkRightAlt");
            return "VK 0x" + vk.ToString("X2");
        }

        private async void OnHandSwitchToggled(object sender, RoutedEventArgs e)
        {
            if (_suppress || !_loaded)
            {
                return;
            }
            _handSwitchEnabled = HandSwitchToggle.IsOn;
            await SaveAsync();
        }

        private async void OnHandSwitchKeyClick(object sender, RoutedEventArgs e)
        {
            if (!_loaded || _capturingKey)
            {
                return;
            }
            int previousKey = _handSwitchKey;
            int previousKeyCount = _handSwitchKeys.Count;
            bool previousEnabled = _handSwitchEnabled;
            _capturingKey = true;
            HandSwitchKeyButton.IsEnabled = false;
            UpdateHandSwitchKeyButton();
            bool completed = false;
            try
            {
                using (HttpClient client = await LocalServiceAuth.CreateHttpClientAsync())
                using (HttpStringContent content = new HttpStringContent(
                    "{}", UnicodeEncoding.Utf8, "application/json"))
                using (HttpResponseMessage response = await client.PostAsync(CaptureUri, content))
                {
                    response.EnsureSuccessStatusCode();
                    for (int i = 0; i < 100; i++)
                    {
                        await Task.Delay(150);
                        try
                        {
                            using (HttpResponseMessage poll = await client.GetAsync(SettingsUri))
                            {
                                poll.EnsureSuccessStatusCode();
                                JsonObject json = JsonObject.Parse(await poll.Content.ReadAsStringAsync());
                                if (json.GetNamedBoolean("capturing_hand_key", false))
                                {
                                    continue;
                                }
                                JsonObject settings = json.GetNamedObject("settings", new JsonObject());
                                _handSwitchKey = (int)Math.Round(settings.GetNamedNumber("hand_switch_key", _handSwitchKey));
                                _handSwitchEnabled = settings.GetNamedBoolean("hand_switch_enabled", _handSwitchEnabled);
                                ReadHandSwitchKeys(settings);
                                _suppress = true;
                                HandSwitchToggle.IsOn = _handSwitchEnabled;
                                _suppress = false;
                                completed = true;
                                break;
                            }
                        }
                        catch (Exception)
                        {
                        }
                    }
                }
                if (!completed)
                {
                    SetStatus("SwitchSoundKeyCaptureFailed");
                }
                else if (_handSwitchKey != previousKey
                    || _handSwitchKeys.Count != previousKeyCount
                    || _handSwitchEnabled != previousEnabled)
                {
                    SetStatus("SwitchSoundKeyCaptured");
                }
                else
                {
                    SetStatus("SwitchSoundKeyUnchanged");
                }
            }
            catch (Exception ex)
            {
                App.Log("Failed to capture hand switch key: " + ex);
                SetStatus("SwitchSoundKeyCaptureFailed");
            }
            finally
            {
                _capturingKey = false;
                HandSwitchKeyButton.IsEnabled = _loaded;
                ImportCfgButton.IsEnabled = _loaded;
                AutoCfgButton.IsEnabled = _loaded;
                UpdateHandSwitchKeyButton();
            }
        }

        private async void OnImportCfgClick(object sender, RoutedEventArgs e)
        {
            if (!_loaded || _capturingKey)
            {
                return;
            }
            try
            {
                FileOpenPicker picker = new FileOpenPicker
                {
                    SuggestedStartLocation = PickerLocationId.ComputerFolder,
                    ViewMode = PickerViewMode.List
                };
                picker.FileTypeFilter.Add(".cfg");
                StorageFile file = await picker.PickSingleFileAsync();
                if (file == null)
                {
                    return;
                }
                await ImportCfgAsync(file.Path);
            }
            catch (Exception ex)
            {
                App.Log("Failed to pick cfg file: " + ex);
                SetStatus("SwitchSoundCfgFailed");
            }
        }

        private async void OnAutoCfgClick(object sender, RoutedEventArgs e)
        {
            if (!_loaded || _capturingKey)
            {
                return;
            }
            await ImportCfgAsync(null);
        }

        private async Task ImportCfgAsync(string path)
        {
            ImportCfgButton.IsEnabled = false;
            AutoCfgButton.IsEnabled = false;
            try
            {
                JsonObject payload = new JsonObject();
                if (!string.IsNullOrWhiteSpace(path))
                {
                    payload.SetNamedValue("path", JsonValue.CreateStringValue(path));
                }
                using (HttpClient client = await LocalServiceAuth.CreateHttpClientAsync())
                using (HttpStringContent content = new HttpStringContent(
                    payload.Stringify(), UnicodeEncoding.Utf8, "application/json"))
                using (HttpResponseMessage response = await client.PostAsync(ImportCfgUri, content))
                {
                    if (!response.IsSuccessStatusCode)
                    {
                        App.Log("CFG import failed: " + (int)response.StatusCode + " " + await response.Content.ReadAsStringAsync());
                        SetStatus(string.IsNullOrWhiteSpace(path) ? "SwitchSoundCfgAutoFailed" : "SwitchSoundCfgFailed");
                        return;
                    }
                    JsonObject json = JsonObject.Parse(await response.Content.ReadAsStringAsync());
                    if (!json.GetNamedBoolean("imported", false))
                    {
                        SetStatus("SwitchSoundCfgNoKeys");
                        return;
                    }
                    JsonArray keys = json.GetNamedArray("keys", new JsonArray());
                    _handSwitchKeys.Clear();
                    foreach (IJsonValue value in keys)
                    {
                        if (value.ValueType != JsonValueType.Number)
                        {
                            continue;
                        }
                        int key = (int)Math.Round(value.GetNumber());
                        if (key > 0 && key <= 254 && !_handSwitchKeys.Contains(key))
                        {
                            _handSwitchKeys.Add(key);
                        }
                    }
                    if (_handSwitchKeys.Count == 0)
                    {
                        SetStatus("SwitchSoundCfgNoKeys");
                        return;
                    }
                    _handSwitchKey = _handSwitchKeys[0];
                    _handSwitchEnabled = true;
                    _suppress = true;
                    HandSwitchToggle.IsOn = true;
                    _suppress = false;
                    UpdateHandSwitchKeyButton();
                    SetStatus("SwitchSoundCfgImported");
                }
            }
            catch (Exception ex)
            {
                App.Log("Failed to import cfg: " + ex);
                SetStatus("SwitchSoundCfgFailed");
            }
            finally
            {
                ImportCfgButton.IsEnabled = _loaded;
                AutoCfgButton.IsEnabled = _loaded;
            }
        }

        private async Task SaveAsync()
        {
            await _saveLock.WaitAsync();
            try
            {
                JsonObject payload = new JsonObject();
                payload.SetNamedValue("enabled", JsonValue.CreateBooleanValue(_enabled));
                payload.SetNamedValue("style", JsonValue.CreateStringValue(_style));
                payload.SetNamedValue("hand_switch_enabled", JsonValue.CreateBooleanValue(_handSwitchEnabled));
                payload.SetNamedValue("hand_switch_key", JsonValue.CreateNumberValue(_handSwitchKey));
                JsonArray handKeys = new JsonArray();
                foreach (int key in _handSwitchKeys)
                {
                    handKeys.Add(JsonValue.CreateNumberValue(key));
                }
                payload.SetNamedValue("hand_switch_keys", handKeys);
                using (HttpClient client = await LocalServiceAuth.CreateHttpClientAsync())
                using (HttpStringContent content = new HttpStringContent(
                    payload.Stringify(), UnicodeEncoding.Utf8, "application/json"))
                using (HttpResponseMessage response = await client.PostAsync(SettingsUri, content))
                {
                    response.EnsureSuccessStatusCode();
                }
                RefreshStatus(true);
            }
            catch (Exception ex)
            {
                App.Log("Failed to save switch sound settings: " + ex);
                SetStatus("SwitchSoundSyncFailed");
            }
            finally
            {
                _saveLock.Release();
            }
        }

        private async void OnPreviewClick(object sender, RoutedEventArgs e)
        {
            if (string.IsNullOrEmpty(_style))
            {
                return;
            }
            ComboBoxItem item = PreviewWeaponSelector.SelectedItem as ComboBoxItem;
            if (item == null || !(item.Tag is string))
            {
                return;
            }
            string weapon = (string)item.Tag;
            PreviewButton.IsEnabled = false;
            try
            {
                JsonObject request = new JsonObject();
                request.SetNamedValue("style", JsonValue.CreateStringValue(_style));
                request.SetNamedValue("weapon", JsonValue.CreateStringValue(weapon));
                using (HttpClient client = await LocalServiceAuth.CreateHttpClientAsync())
                using (HttpStringContent content = new HttpStringContent(
                    request.Stringify(), UnicodeEncoding.Utf8, "application/json"))
                using (HttpResponseMessage response = await client.PostAsync(TestUri, content))
                {
                    response.EnsureSuccessStatusCode();
                }
                SetStatus("SwitchSoundPreviewStarted");
            }
            catch (Exception ex)
            {
                App.Log("Failed to preview switch sound: " + ex);
                SetStatus("SwitchSoundPreviewFailed");
            }
            finally
            {
                UpdatePreviewButton();
            }
        }

        private async void OnOpenFolderClick(object sender, RoutedEventArgs e)
        {
            try
            {
                StorageFolder local = ApplicationData.Current.LocalFolder;
                StorageFolder folder = await local.CreateFolderAsync("SwitchSounds", CreationCollisionOption.OpenIfExists);
                bool launched = await Windows.System.Launcher.LaunchFolderAsync(folder);
                if (!launched)
                {
                    SetStatus("SwitchSoundOpenFolderFailed");
                }
            }
            catch (Exception ex)
            {
                App.Log("Failed to open switch sound folder: " + ex);
                SetStatus("SwitchSoundOpenFolderFailed");
            }
        }

        private async void OnRefreshClick(object sender, RoutedEventArgs e)
        {
            await LoadAsync();
        }
    }
}
