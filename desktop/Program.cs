using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace ClockCapDesktop
{
    using Data = Dictionary<string, object>;

    internal static class NativeTheme
    {
        private const int DwmwaUseImmersiveDarkMode = 20;
        private const int DwmwaUseImmersiveDarkModeLegacy = 19;
        private const int DwmwaWindowCornerPreference = 33;
        private const int DwmwcpRound = 2;

        [DllImport("dwmapi.dll")]
        private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

        internal static void EnableDarkTitleBar(Window window)
        {
            try
            {
                IntPtr handle = new WindowInteropHelper(window).Handle;
                if (handle == IntPtr.Zero) return;
                int enabled = 1;
                if (DwmSetWindowAttribute(handle, DwmwaUseImmersiveDarkMode, ref enabled, sizeof(int)) != 0)
                    DwmSetWindowAttribute(handle, DwmwaUseImmersiveDarkModeLegacy, ref enabled, sizeof(int));
            }
            catch { }
        }

        internal static void EnableRoundedCorners(Window window)
        {
            try
            {
                IntPtr handle = new WindowInteropHelper(window).Handle;
                if (handle == IntPtr.Zero) return;
                int preference = DwmwcpRound;
                DwmSetWindowAttribute(handle, DwmwaWindowCornerPreference, ref preference, sizeof(int));
            }
            catch { }
        }
    }

    internal static class AppDialog
    {
        internal static bool Confirm(Window owner, string title, string message, string confirmText, string cancelText, bool warning)
        {
            return Show(owner, title, message, confirmText, cancelText, warning, false);
        }

        internal static void Info(Window owner, string title, string message, bool monospace)
        {
            Show(owner, title, message, null, "知道了", false, monospace);
        }

        private static bool Show(Window owner, string title, string message, string confirmText, string cancelText, bool warning, bool monospace)
        {
            bool accepted = false;
            var dialog = new Window {
                Owner = owner,
                WindowStartupLocation = WindowStartupLocation.CenterOwner,
                WindowStyle = WindowStyle.None,
                ResizeMode = ResizeMode.NoResize,
                ShowInTaskbar = false,
                SizeToContent = SizeToContent.Height,
                Width = monospace ? 440 : 380,
                Background = (Brush)owner.FindResource("Surface"),
                Foreground = (Brush)owner.FindResource("Ink"),
                FontFamily = owner.FontFamily,
                FontSize = 13.5,
                UseLayoutRounding = true
            };
            TextOptions.SetTextRenderingMode(dialog, TextRenderingMode.Grayscale);
            TextOptions.SetTextFormattingMode(dialog, TextFormattingMode.Display);
            dialog.SourceInitialized += (sender, args) => NativeTheme.EnableRoundedCorners(dialog);

            var root = new Border {
                Background = (Brush)owner.FindResource("Surface"),
                BorderBrush = (Brush)owner.FindResource(warning ? "AlertBorder" : "ControlFillHover"),
                BorderThickness = new Thickness(1),
                Padding = new Thickness(24, 22, 24, 20)
            };

            var stack = new StackPanel();
            stack.Children.Add(new TextBlock {
                Text = title,
                FontSize = 16,
                FontWeight = FontWeights.SemiBold,
                Foreground = (Brush)owner.FindResource(warning ? "Alert" : "Ink"),
                TextWrapping = TextWrapping.Wrap
            });
            stack.Children.Add(new TextBlock {
                Text = message,
                FontSize = monospace ? 12.5 : 13,
                FontFamily = monospace ? new FontFamily("Cascadia Mono, Consolas, Segoe UI") : owner.FontFamily,
                Foreground = (Brush)owner.FindResource("Secondary"),
                TextWrapping = TextWrapping.Wrap,
                LineHeight = 20,
                Margin = new Thickness(0, 10, 0, 20)
            });

            var buttons = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right };
            var cancel = new Button {
                Content = cancelText,
                Style = (Style)owner.FindResource(confirmText == null ? "SmallPrimaryButton" : "SmallPillButton"),
                IsCancel = true,
                MinWidth = 76
            };
            cancel.Click += (sender, args) => { accepted = false; dialog.Close(); };
            buttons.Children.Add(cancel);

            if (confirmText != null)
            {
                var confirm = new Button {
                    Content = confirmText,
                    Style = (Style)owner.FindResource("SmallPrimaryButton"),
                    Margin = new Thickness(10, 0, 0, 0),
                    MinWidth = 88
                };
                confirm.Click += (sender, args) => { accepted = true; dialog.Close(); };
                buttons.Children.Add(confirm);
            }

            stack.Children.Add(buttons);
            root.Child = stack;
            dialog.Content = root;
            dialog.Loaded += (sender, args) => cancel.Focus();

            double previousOpacity = owner.Opacity;
            owner.Opacity = 0.88;
            try
            {
                dialog.ShowDialog();
            }
            finally
            {
                owner.Opacity = previousOpacity;
            }
            return accepted;
        }
    }

    internal static class CrashLog
    {
        internal static readonly string File = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "ClockCap", "desktop.log");

        internal static void Write(string message)
        {
            try
            {
                Directory.CreateDirectory(Path.GetDirectoryName(File));
                if (System.IO.File.Exists(File) && new FileInfo(File).Length > 1024 * 1024)
                {
                    string rotated = File + ".1";
                    if (System.IO.File.Exists(rotated)) System.IO.File.Delete(rotated);
                    System.IO.File.Move(File, rotated);
                }
                System.IO.File.AppendAllText(File, DateTime.Now.ToString("o") + " " + message + Environment.NewLine);
            }
            catch { }
        }
    }

    internal static class Program
    {
        static Program()
        {
            RenderOptions.ProcessRenderMode = RenderMode.SoftwareOnly;
            AppDomain.CurrentDomain.UnhandledException += (sender, args) =>
                CrashLog.Write("unhandled " + args.ExceptionObject);
            TaskScheduler.UnobservedTaskException += (sender, args) =>
            {
                CrashLog.Write("unobserved " + args.Exception);
                args.SetObserved();
            };
        }

        [STAThread]
        private static int Main(string[] args)
        {
            bool autoStarted = args != null && args.Any(arg => String.Equals(arg, "--autostart", StringComparison.OrdinalIgnoreCase));
            CrashLog.Write("start render=" + RenderOptions.ProcessRenderMode + " autostart=" + autoStarted);
            Dashboard dashboard = null;
            using (var singleInstance = new SingleInstance())
            {
                if (!singleInstance.TryAcquire(() =>
                {
                    if (dashboard != null) dashboard.ActivateFromOtherInstance();
                }))
                {
                    return 0;
                }

                try
                {
                    StartupManager.SyncPathIfEnabled();
                    DesktopSettings settings = DesktopSettings.Load();

                    var app = new Application();
                    app.ShutdownMode = ShutdownMode.OnExplicitShutdown;
                    app.DispatcherUnhandledException += (sender, eventArgs) =>
                    {
                        CrashLog.Write("dispatcher " + eventArgs.Exception);
                        MessageBox.Show(eventArgs.Exception.Message, "ClockCap 发生错误", MessageBoxButton.OK, MessageBoxImage.Error);
                        eventArgs.Handled = true;
                    };
                    app.Resources.MergedDictionaries.Add((ResourceDictionary)Load("Theme.xaml"));
                    var window = (Window)Load("MainWindow.xaml");
                    ApplyWindowIcon(window);
                    window.SourceInitialized += (sender, eventArgs) => NativeTheme.EnableDarkTitleBar(window);
                    window.Closed += (sender, eventArgs) => CrashLog.Write("window closed");
                    dashboard = new Dashboard(window, settings, singleInstance);
                    dashboard.Attach();

                    if (autoStarted && settings.HideToTray)
                    {
                        dashboard.StartSilentBackground();
                        return app.Run();
                    }
                    return app.Run(window);
                }
                catch (Exception error)
                {
                    CrashLog.Write("startup " + error);
                    MessageBox.Show(error.Message, "ClockCap 启动失败", MessageBoxButton.OK, MessageBoxImage.Error);
                    return 1;
                }
            }
        }

        internal static object Load(string name)
        {
            using (Stream stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("ClockCap." + name))
            {
                if (stream == null) throw new InvalidOperationException("界面资源缺失：" + name);
                return XamlReader.Load(stream);
            }
        }

        private static void ApplyWindowIcon(Window window)
        {
            try
            {
                using (Stream stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("ClockCap.ClockCap.ico"))
                {
                    if (stream == null) return;
                    var decoder = BitmapDecoder.Create(stream, BitmapCreateOptions.PreservePixelFormat, BitmapCacheOption.OnLoad);
                    if (decoder.Frames.Count > 0) window.Icon = decoder.Frames[0];
                }
            }
            catch { }
        }
    }

    internal sealed class GpuChoice
    {
        internal string Uuid;
        internal string Name;
        public string Label { get { return Name + " · " + Uuid.Substring(Uuid.Length - 8); } }
        public override string ToString() { return Label; }
    }

    internal sealed class Snapshot
    {
        internal Data Probe;
        internal Data Cpu;
        internal Data Gpu;
        internal Data GpuCurve;
        internal Data AmdGpu;
        internal LibreTemperatures Libre;
        internal string GpuUuid;
        internal string ProbeError;
        internal string CpuError;
        internal string GpuError;
        internal string AmdGpuError;

        private static Data Read(string args, string kind, out string error)
        {
            try { error = null; return Bridge.Read(args, kind); }
            catch (Exception failure) { error = failure.Message; return null; }
        }

        internal static Snapshot Query(string selected)
        {
            var snapshot = new Snapshot();
            Data report = Read(
                Bridge.IsGpuId(selected) ? "dashboard --json --gpu " + selected : "dashboard --json",
                "dashboard",
                out snapshot.ProbeError);
            snapshot.Libre = LibreTemperatures.Read();
            if (report == null) return snapshot;
            snapshot.Probe = Bridge.Object(report, "probe");
            snapshot.ProbeError = snapshot.Probe == null ? "桌面界面无法读取探测结果。" : null;
            snapshot.Cpu = Section(report, "cpu", "cpu_status", out snapshot.CpuError);
            snapshot.GpuUuid = Bridge.Text(report, "gpu_uuid");
            if (!Bridge.IsGpuId(snapshot.GpuUuid)) snapshot.GpuUuid = selected;
            snapshot.Gpu = Section(report, "gpu", "gpu_offset_status", out snapshot.GpuError);
            snapshot.GpuCurve = Bridge.Object(report, "gpu_curve");
            snapshot.AmdGpu = Section(report, "amd_gpu", "gpu_amd_status", out snapshot.AmdGpuError);
            return snapshot;
        }

        private static Data Section(Data report, string key, string kind, out string error)
        {
            Data section = Bridge.Object(report, key);
            error = null;
            if (section == null) return null;
            if (Bridge.Number(section, "schema_version") != 1 || Bridge.Text(section, "kind") != kind)
            {
                error = "桌面界面无法读取当前版本的 ClockCap 状态。";
                return null;
            }
            if (!Bridge.Flag(section, "ok"))
            {
                var obs = Bridge.Object(section, "observation");
                error = Bridge.Text(section, "error")
                    ?? Bridge.Text(section, "observation_error")
                    ?? Bridge.Text(obs, "clock_error")
                    ?? Bridge.Text(obs, "offset_error")
                    ?? "ClockCap 命令失败。";
            }
            return section;
        }
    }

    internal sealed class Dashboard
    {
        private readonly Window window;
        private readonly bool administrator;
        private readonly DesktopSettings settings;
        private readonly SingleInstance singleInstance;
        private TrayHost tray;
        private Snapshot current = new Snapshot();
        private bool busy;
        private bool rendering;
        private bool closing;
        private bool forceExit;
        private bool initialized;
        private bool updatingPreferenceControls;
        private string notice;
        private string homeGpuUuid;
        private string homeGpuBaseUuid;
        private bool gpuStatusCurrent;
        private string currentCpuSchemeFull;
        private string currentGpuUuidFull;
        private string currentPstatesDetails;
        private ReadyUpdate readyUpdate;

        private sealed class Operation
        {
            internal readonly string Arguments;
            internal readonly Func<Snapshot, string> Confirm;

            internal Operation(string arguments, Func<Snapshot, string> confirm)
            {
                Arguments = arguments;
                Confirm = confirm;
            }
        }

        internal Dashboard(Window window, DesktopSettings settings, SingleInstance singleInstance)
        {
            this.window = window;
            this.settings = settings ?? new DesktopSettings();
            this.singleInstance = singleInstance;
            using (var identity = WindowsIdentity.GetCurrent())
                administrator = new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator);
        }

        private T Ui<T>(string name) where T : FrameworkElement { return (T)window.FindName(name); }
        private Brush Res(string key) { return (Brush)window.FindResource(key); }
        private Style StyleRes(string key) { return (Style)window.FindResource(key); }
        private void Text(string name, string text) { Ui<TextBlock>(name).Text = text; }
        private void Visible(string name, bool visible) { Ui<FrameworkElement>(name).Visibility = visible ? Visibility.Visible : Visibility.Collapsed; }
        private void Shown(string name, bool shown) { Ui<FrameworkElement>(name).Visibility = shown ? Visibility.Visible : Visibility.Hidden; }
        private void Enabled(string name, bool value) { Ui<FrameworkElement>(name).IsEnabled = value; }
        private GpuChoice Selection { get { return Ui<ComboBox>("GpuPicker").SelectedItem as GpuChoice; } }
        private bool IsAmd { get { return Bridge.IsAmdId(current.GpuUuid); } }
        private Data ActiveGpuData { get { return IsAmd ? current.AmdGpu : current.Gpu; } }
        private string ActiveGpuError { get { return IsAmd ? current.AmdGpuError : current.GpuError; } }
        private Data AmdClock { get { return Bridge.Object(Bridge.Object(current.AmdGpu, "observation"), "clock"); } }
        private Data Pending { get { return Bridge.Object(ActiveGpuData, "recovery"); } }
        private string RecoveryState { get { return Bridge.Text(Pending, "state"); } }
        private string RecordId { get { return Bridge.Text(Pending, "id"); } }
        private bool ReadyToRestore
        {
            get { return gpuStatusCurrent && (RecoveryState == "original_already_present"
                || (RecoveryState == "ready_to_restore" && (IsAmd || GpuCurveSafe))); }
        }
        private Data CpuRecord { get { return Bridge.Object(current.Cpu, "recovery"); } }
        private bool CpuPending { get { return CpuRecord != null; } }
        private string CpuState { get { return Bridge.Text(CpuRecord, "state"); } }
        private bool CpuReadyToRestore { get { return CpuState == "ready_to_restore" || CpuState == "original_already_inactive"; } }

        internal void Attach()
        {
            tray = new TrayHost(
                () => window.Dispatcher.BeginInvoke((Action)ShowAndActivate),
                () => window.Dispatcher.BeginInvoke((Action)ExitApplication));
            tray.Visible = settings.HideToTray;

            SyncPreferenceControls();

            window.Loaded += async (sender, args) =>
            {
                CrashLog.Write("loaded");
                if (!initialized)
                {
                    initialized = true;
                    await Refresh(true);
                    StartBackgroundUpdateCheck();
                }
            };
            window.Closing += (sender, args) =>
            {
                if (busy)
                {
                    args.Cancel = true;
                    return;
                }
                if (!forceExit && settings.HideToTray)
                {
                    args.Cancel = true;
                    window.Hide();
                    return;
                }
                closing = true;
            };
            window.Closed += (sender, args) =>
            {
                closing = true;
                DisposeTray();
                if (Application.Current != null) Application.Current.Shutdown();
            };
            Ui<Button>("AdvancedButton").Click += (sender, args) => ToggleAdvancedView();
            Ui<Button>("UpdateButton").Click += (sender, args) => ApplyReadyUpdate();
            Ui<CheckBox>("AutoStartToggle").Checked += (sender, args) => OnAutoStartChanged(true);
            Ui<CheckBox>("AutoStartToggle").Unchecked += (sender, args) => OnAutoStartChanged(false);
            Ui<CheckBox>("HideToTrayToggle").Checked += (sender, args) => OnHideToTrayChanged(true);
            Ui<CheckBox>("HideToTrayToggle").Unchecked += (sender, args) => OnHideToTrayChanged(false);
            foreach (string name in new[] { "HomeCpuCheck", "HomeGpuCheck" })
            {
                Ui<CheckBox>(name).Checked += (sender, args) => Controls();
                Ui<CheckBox>(name).Unchecked += (sender, args) => Controls();
            }
            foreach (string name in new[] { "HomeCpuPercent", "HomeGpuPercent" })
                Ui<Slider>(name).ValueChanged += (sender, args) => Controls();
            Ui<Button>("HomeAction").Click += async (sender, args) => await HomeAction();
            Ui<Button>("RefreshButton").Click += async (sender, args) => await Refresh(true);
            Ui<Button>("RecoveryRetry").Click += async (sender, args) => await Refresh(true);
            Ui<Button>("CpuRecoveryRetry").Click += async (sender, args) => await Refresh(true);
            Ui<Button>("CpuRecoveryDeviceButton").Click += (sender, args) => CopyText(currentCpuSchemeFull, "已复制活动电源方案 GUID");
            Ui<Button>("RecoveryDeviceButton").Click += (sender, args) => CopyText(currentGpuUuidFull, "已复制完整 GPU UUID");
            Ui<Button>("RecoveryPstatesButton").Click += (sender, args) => ShowPstatesDialog();
            Ui<Button>("LibreGpuTemperatures").Click += (sender, args) => {
                if (gpuStatusCurrent && current.Libre != null && current.Libre.Gpus.Length != 0)
                    AppDialog.Info(window, "LibreHardwareMonitor · 显卡温度",
                        String.Join(Environment.NewLine, current.Libre.Gpus), false);
            };
            Ui<ComboBox>("GpuPicker").SelectionChanged += async (sender, args) => {
                if (rendering || busy) return;
                var selected = Selection;
                string uuid = selected == null ? null : selected.Uuid;
                if (uuid == current.GpuUuid) return;
                Text("HomeGpuTemperature", "温度正在读取…");
                Text("GpuRecoveryTemperature", "温度正在读取…");
                await Refresh(true);
            };
            Ui<ComboBox>("CpuMode").SelectionChanged += (sender, args) => Controls();
            foreach (string field in new[] { "CpuTarget", "CpuBase", "GpuTarget", "GpuUuid", "HomeGpuBase" })
                Ui<TextBox>(field).TextChanged += (sender, args) => Controls();
            Ui<Button>("GpuLookup").Click += async (sender, args) => {
                string requested = Ui<TextBox>("GpuUuid").Text.Trim();
                if (Bridge.IsGpuId(requested)) await Refresh(true, requested);
            };
            Ui<Button>("CpuApply").Click += async (sender, args) => await ApplyCpu();
            Ui<Button>("CpuRestore").Click += async (sender, args) => await RestoreCpu();
            Ui<Button>("GpuApply").Click += async (sender, args) => await ApplyGpu();
            Ui<Button>("GpuRestore").Click += async (sender, args) => await RestoreGpu();
            Ui<Button>("GpuDismiss").Click += async (sender, args) => await DismissGpu();
        }

        internal void StartSilentBackground()
        {
            if (initialized) return;
            initialized = true;
            CrashLog.Write("autostart silent tray");
            window.Dispatcher.BeginInvoke((Action)(async () =>
            {
                await Refresh(false);
                StartBackgroundUpdateCheck();
            }));
        }

        internal void ActivateFromOtherInstance()
        {
            if (closing) return;
            window.Dispatcher.BeginInvoke((Action)ShowAndActivate);
        }

        private void ShowAndActivate()
        {
            if (closing) return;
            if (!window.IsVisible) window.Show();
            if (window.WindowState == WindowState.Minimized) window.WindowState = WindowState.Normal;
            window.Activate();
            window.Topmost = true;
            window.Topmost = false;
            window.Focus();
        }

        private void ExitApplication()
        {
            if (busy)
            {
                ShowAndActivate();
                Text("StatusLine", "正在执行硬件操作，请稍候再退出");
                return;
            }
            forceExit = true;
            closing = true;
            DisposeTray();
            if (window.IsVisible)
            {
                window.Close();
            }
            else if (Application.Current != null)
            {
                Application.Current.Shutdown();
            }
        }

        private void DisposeTray()
        {
            if (tray != null)
            {
                tray.Dispose();
                tray = null;
            }
        }

        private void SyncPreferenceControls()
        {
            updatingPreferenceControls = true;
            try
            {
                Ui<CheckBox>("AutoStartToggle").IsChecked = StartupManager.IsEnabled();
                Ui<CheckBox>("HideToTrayToggle").IsChecked = settings.HideToTray;
            }
            finally
            {
                updatingPreferenceControls = false;
            }
        }

        private void OnAutoStartChanged(bool enabled)
        {
            if (updatingPreferenceControls) return;
            string error;
            if (!StartupManager.SetEnabled(enabled, out error))
            {
                SyncPreferenceControls();
                Text("StatusLine", error ?? "开机自启设置失败");
                return;
            }
            Text("StatusLine", enabled ? "已开启开机自启" : "已关闭开机自启");
        }

        private void OnHideToTrayChanged(bool enabled)
        {
            if (updatingPreferenceControls) return;
            settings.HideToTray = enabled;
            settings.Save();
            if (tray != null) tray.Visible = enabled;
            Text("StatusLine", enabled ? "关闭窗口时将隐藏到系统托盘" : "已关闭托盘驻留");
        }

        private void ToggleAdvancedView()
        {
            bool open = Ui<FrameworkElement>("AdvancedView").Visibility != Visibility.Visible;
            Visible("AdvancedView", open);
            Visible("QuickView", !open);
            Ui<Button>("AdvancedButton").Content = open ? "返回" : "高级设置";
            UpdateHome();
        }

        private async void StartBackgroundUpdateCheck()
        {
            try
            {
                await Task.Delay(2000);
                if (closing) return;
                ReadyUpdate found = await Task.Run(() => Updater.CheckAndDownload());
                if (closing || found == null) return;
                readyUpdate = found;
                var button = Ui<Button>("UpdateButton");
                button.Content = "重启更新 v" + found.Version;
                button.Visibility = Visibility.Visible;
            }
            catch { }
        }

        private void ApplyReadyUpdate()
        {
            if (busy || closing || readyUpdate == null) return;
            string error;
            if (!Updater.ApplyAndRestart(readyUpdate, out error))
            {
                Text("StatusLine", error ?? "更新未能启动");
                return;
            }
            forceExit = true;
            closing = true;
            DisposeTray();
            if (singleInstance != null) singleInstance.Dispose();
            if (window.IsVisible)
                window.Close();
            else if (Application.Current != null)
                Application.Current.Shutdown();
        }

        private void CopyText(string value, string feedback)
        {
            if (String.IsNullOrWhiteSpace(value)) return;
            try
            {
                Clipboard.SetText(value);
                Text("StatusLine", feedback);
            }
            catch { }
        }

        private void ShowPstatesDialog()
        {
            if (String.IsNullOrWhiteSpace(currentPstatesDetails)) return;
            AppDialog.Info(window, "GPU P0–P15 偏移详情", currentPstatesDetails, true);
        }

        private void RestartAsAdministrator()
        {
            try
            {
                string exe = Assembly.GetExecutingAssembly().Location;
                var start = new ProcessStartInfo(exe) {
                    UseShellExecute = true,
                    Verb = "runas",
                    WorkingDirectory = AppDomain.CurrentDomain.BaseDirectory
                };
                if (singleInstance != null) singleInstance.Dispose();
                Process.Start(start);
                forceExit = true;
                closing = true;
                DisposeTray();
                window.Close();
            }
            catch (Win32Exception)
            {
                if (singleInstance != null) singleInstance.TryAcquire(ActivateFromOtherInstance);
                Text("StatusLine", "已取消管理员授权");
            }
            catch (Exception error)
            {
                if (singleInstance != null) singleInstance.TryAcquire(ActivateFromOtherInstance);
                Text("StatusLine", "无法以管理员身份重启 · " + error.Message);
            }
        }

        private async Task Refresh(bool manual, string requestedGpu = null)
        {
            if (busy || closing) return;
            var selected = Selection;
            string uuid = homeGpuUuid ?? requestedGpu ?? (selected == null ? null : selected.Uuid);
            busy = true;
            notice = null;
            CrashLog.Write("refresh " + (uuid ?? "-"));
            if (manual) Text("StatusLine", "正在读取硬件状态…");
            Controls();
            try
            {
                current = await Task.Run(() => Snapshot.Query(uuid));
                gpuStatusCurrent = true;
                ReleaseHomeGpuIfClear();
                if (!closing) Render();
                CrashLog.Write("refresh done");
            }
            catch (Exception error)
            {
                gpuStatusCurrent = false;
                CrashLog.Write("refresh error " + error);
                notice = "刷新失败 · " + error.Message;
                if (!closing) Render();
            }
            finally
            {
                busy = false;
                if (!closing) Controls();
            }
        }

        private void Render()
        {
            rendering = true;
            try
            {
                var previous = Selection;
                var choices = Bridge.Array(current.Probe, "nvidia_gpus").Select(entry => entry as Data)
                    .Where(entry => Bridge.IsUuid(Bridge.Text(entry, "uuid")))
                    .Select(entry => new GpuChoice { Uuid = Bridge.Text(entry, "uuid"), Name = Bridge.Text(entry, "name") ?? "NVIDIA GPU" }).ToList();
                choices.AddRange(Bridge.Array(current.Probe, "amd_gpus").Select(entry => entry as Data)
                    .Where(entry => Bridge.IsAmdId(Bridge.Text(entry, "id")))
                    .Select(entry => new GpuChoice { Uuid = Bridge.Text(entry, "id"), Name = Bridge.Text(entry, "name") ?? "AMD Radeon GPU" }));
                if (previous != null && choices.All(choice => choice.Uuid != previous.Uuid)) choices.Add(previous);
                if (Bridge.IsGpuId(current.GpuUuid) && choices.All(choice => choice.Uuid != current.GpuUuid))
                    choices.Add(new GpuChoice {
                        Uuid = current.GpuUuid,
                        Name = Bridge.Text(Bridge.Object(ActiveGpuData, "observation"), "model") ?? "手动查询 GPU"
                    });
                var picker = Ui<ComboBox>("GpuPicker");
                var old = picker.ItemsSource as IEnumerable<GpuChoice>;
                if (old == null || !old.Select(choice => choice.Uuid).SequenceEqual(choices.Select(choice => choice.Uuid)))
                    picker.ItemsSource = choices;
                picker.SelectedItem = ((IEnumerable<GpuChoice>)picker.ItemsSource).FirstOrDefault(choice => choice.Uuid == current.GpuUuid);
                if (homeGpuBaseUuid != current.GpuUuid)
                {
                    bool wasAmd = Bridge.IsAmdId(homeGpuBaseUuid);
                    homeGpuBaseUuid = current.GpuUuid;
                    Ui<TextBox>("HomeGpuBase").Clear();
                    Ui<CheckBox>("HomeGpuCheck").IsChecked = false;
                    if (wasAmd != IsAmd)
                    {
                        int? amdCurrent = Bridge.Number(AmdClock, "current_max_mhz");
                        Ui<TextBox>("GpuTarget").Text = IsAmd
                            ? (amdCurrent.HasValue ? Bridge.Number(amdCurrent.Value) : "")
                            : "-100";
                    }
                }
                Text("GpuTargetLabel", IsAmd ? "最大频率上限" : "时钟偏移");
                if (!GpuCurveSafe) Ui<CheckBox>("HomeGpuCheck").IsChecked = false;

                var cpu = Bridge.Object(current.Probe, "cpu");
                string cpuName = Bridge.Text(cpu, "name") ?? "未读取到处理器";
                Text("HomeCpuName", cpuName);
                var libre = gpuStatusCurrent ? current.Libre : null;
                bool libreGpuPresent = libre != null && libre.Gpus.Length != 0;
                Text("HomeGpuName", Selection == null ? (libreGpuPresent ? "LibreHardwareMonitor 监测" : "未读取到支持的显卡") : Selection.Name);
                string cpuMissingTemp = HasDefaultPawnIo() ? "温度暂不可用" : "温度暂不可用 · 未检测到 PawnIO";
                string cpuTemperature = TemperatureText("封装温度", cpu, "package_temperature_celsius")
                    ?? TemperatureText("最高核心温度", cpu, "hottest_core_celsius")
                    ?? (libre == null || libre.Cpu == null ? cpuMissingTemp : libre.Cpu + " · LHM");
                Text("HomeCpuTemperature", cpuTemperature);
                Text("CpuRecoveryTemperature", cpuTemperature);
                int? cpuTurbo = Bridge.Number(cpu, "max_turbo_mhz");
                string baseRange = Range(Bridge.Number(cpu, "minimum_mhz"), Bridge.Number(cpu, "maximum_mhz"));
                Text("CpuReading", cpuTurbo.HasValue ? "睿频 " + MHz(cpuTurbo) + " · 基准 " + baseRange : "基准 " + baseRange);
                var limits = Bridge.Array(current.Cpu, "frequency_classes");
                Text("CpuPolicy", current.CpuError != null ? "无法读取电源方案。" :
                    String.Join(Environment.NewLine, limits.Select((row, i) => row as Data == null ? "类别 " + i + " 不可用"
                        : "类别 " + i + " · AC " + Cap(Bridge.Number(row as Data, "ac_mhz"))
                            + " / DC " + Cap(Bridge.Number(row as Data, "dc_mhz")))));

                var measured = IsAmd
                    ? Bridge.Array(current.Probe, "amd_gpus").Select(entry => entry as Data)
                        .FirstOrDefault(entry => current.GpuUuid != null
                            && String.Equals(Bridge.Text(entry, "id"), current.GpuUuid, StringComparison.OrdinalIgnoreCase))
                    : Bridge.Array(current.Probe, "nvidia_gpus").Select(entry => entry as Data)
                        .FirstOrDefault(entry => current.GpuUuid != null
                            && String.Equals(Bridge.Text(entry, "uuid"), current.GpuUuid, StringComparison.OrdinalIgnoreCase));
                string gpuTemperature = TemperatureText("核心温度", measured, "temperature_celsius") ?? "温度暂不可用";
                Text("HomeGpuTemperature", gpuTemperature);
                Text("GpuRecoveryTemperature", gpuTemperature);
                Visible("HomeGpuTemperature", Selection != null || !libreGpuPresent);
                Visible("LibreGpuTemperatures", libreGpuPresent);
                Text("LibreGpuSummary", !libreGpuPresent ? "" : libre.Gpus.Length == 1
                    ? "LHM · " + libre.Gpus[0] : "查看 " + libre.Gpus.Length + " 张显卡温度 · LHM");
                int? measuredCore = Bridge.Number(measured, "core_mhz");
                int? driverPlatform = IsAmd ? Bridge.Number(AmdClock, "current_max_mhz") : Bridge.Number(current.GpuCurve, "driver_mhz");
                int? maxCore = Bridge.Number(measured, "max_core_mhz");

                var observation = Bridge.Object(ActiveGpuData, "observation");
                string driver = Bridge.Text(observation, "driver") ?? Bridge.Text(measured, "driver") ?? "—";
                string gpuClockSummary = driverPlatform.HasValue ? (IsAmd ? "上限 " : "曲线 ") + MHz(driverPlatform)
                    : maxCore.HasValue ? "上限 " + MHz(maxCore)
                    : "实时 " + MHz(measuredCore);
                Text("GpuReading", gpuClockSummary + " · 驱动 " + driver);
                var gpuError = ActiveGpuError
                    ?? Bridge.Text(ActiveGpuData, "observation_error")
                    ?? Bridge.Text(observation, IsAmd ? "clock_error" : "offset_error");
                var discoveryError = current.ProbeError
                    ?? (choices.Count == 0 ? (Bridge.Text(current.Probe, "nvidia_error") ?? Bridge.Text(current.Probe, "amd_error")) : null);
                bool showLookup = choices.Count == 0;
                Visible("GpuLookupRow", showLookup);
                Visible("GpuPicker", !showLookup);
                Text("GpuPolicy", Selection == null ? "未发现可查询的显卡。"
                    : IsAmd ? "当前上限 " + MHz(Bridge.Number(AmdClock, "current_max_mhz")) + (gpuError == null ? "" : " · 上限读回不可用")
                    : "当前偏移 " + OffsetText(current.Gpu) + (gpuError == null ? "" : " · 偏移读回不可用"));

                RenderCpuRecovery();
                RenderRecovery();
                string readFailure = current.CpuError ?? gpuError ?? discoveryError;
                Text("StatusLine", notice ?? (readFailure != null ? "部分状态读取失败 · " + readFailure :
                    DateTime.Now.ToString("HH:mm:ss")));
            }
            finally { rendering = false; }
        }

        private static bool HasDefaultPawnIo()
        {
            try
            {
                string programFiles = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
                return !String.IsNullOrEmpty(programFiles)
                    && File.Exists(Path.Combine(programFiles, "PawnIO", "PawnIOLib.dll"));
            }
            catch { return false; }
        }

        private string TemperatureText(string label, Data device, string field)
        {
            int? celsius = gpuStatusCurrent ? Bridge.Number(device, field) : null;
            return celsius.HasValue ? label + " " + celsius.Value.ToString(CultureInfo.InvariantCulture) + " °C" : null;
        }

        private static string MHz(int? value) { return value.HasValue ? value.Value.ToString("N0", CultureInfo.InvariantCulture) + " MHz" : "—"; }
        private static string Cap(int? value) { return value == 0 ? "未设上限" : MHz(value); }
        private static string Range(int? min, int? max)
        {
            return !min.HasValue || min == max ? MHz(max) : min.Value.ToString("N0", CultureInfo.InvariantCulture) + "–" + MHz(max);
        }
        private static string ShortId(string value)
        {
            if (String.IsNullOrEmpty(value) || value.Length <= 14) return value ?? "—";
            return value.Substring(0, 8) + "…" + value.Substring(value.Length - 4);
        }
        private static object[] Offsets(Data gpu)
        {
            return Bridge.Array(Bridge.Object(Bridge.Object(gpu, "observation"), "offsets"), "pstate_mhz");
        }
        private static bool Uniform(Data gpu, int expected)
        {
            var values = Offsets(gpu);
            return values.Length == 16 && values.All(value => Bridge.AsInt(value) == expected);
        }
        private static string OffsetText(Data gpu)
        {
            var values = Offsets(gpu);
            if (values.Length == 0) return "无法读取";
            if (values.All(value => Object.Equals(Bridge.AsInt(value), Bridge.AsInt(values[0])))) return MHz(Bridge.AsInt(values[0]));
            return "P-state 不同";
        }

        private void RenderCpuRecovery()
        {
            var record = CpuRecord;
            bool active = record != null;
            Visible("CpuRecoveryView", active);
            Visible("CpuNormalView", !active);
            var card = Ui<Border>("CpuCard");
            if (!active)
            {
                card.Background = Res("Surface");
                card.BorderBrush = Brushes.Transparent;
                currentCpuSchemeFull = null;
                return;
            }

            string state = CpuState;
            string title, reason;
            switch (state)
            {
                case "ready_to_restore":
                    title = "处理器 · 可恢复";
                    reason = "当前正在使用 ClockCap 临时电源方案。";
                    break;
                case "original_already_inactive":
                    title = "处理器 · 已改用其他方案";
                    reason = "可完成恢复并清理 ClockCap 记录，保留当前方案。";
                    break;
                case "original_missing":
                    title = "处理器 · 原方案不存在";
                    reason = "请先在 Windows 改选其他电源方案后再重新检测。";
                    break;
                default:
                    title = "处理器 · 暂无法恢复";
                    reason = "请重新检测后再选择操作。";
                    break;
            }

            bool ready = CpuReadyToRestore;
            currentCpuSchemeFull = Bridge.Text(current.Cpu, "active_scheme");
            string orig = Bridge.Text(record, "original_scheme");
            string temp = Bridge.Text(record, "clockcap_scheme");
            Text("CpuRecoveryTitle", title);
            Ui<TextBlock>("CpuRecoveryTitle").Foreground = Res(ready ? "Ink" : "Alert");
            Text("CpuRecoveryDevice", "活动方案 " + ShortId(currentCpuSchemeFull));
            Ui<Button>("CpuRecoveryDeviceButton").ToolTip = String.IsNullOrEmpty(currentCpuSchemeFull)
                ? "无活动方案" : "点击复制：" + currentCpuSchemeFull;
            Text("CpuRecoveryOriginal", ShortId(orig));
            Ui<TextBlock>("CpuRecoveryOriginal").ToolTip = orig;
            Text("CpuRecoveryTemporary", ShortId(temp));
            Ui<TextBlock>("CpuRecoveryTemporary").ToolTip = temp;
            Text("CpuRecoveryRequested", MHz(Bridge.Number(record, "requested_mhz")));
            Ui<TextBlock>("CpuRecoveryRequested").Foreground = Res(ready ? "Ink" : "Alert");
            Text("CpuRecoveryReason", reason);
            card.Background = Res(ready ? "Surface" : "AlertSurface");
            card.BorderBrush = ready ? Brushes.Transparent : Res("AlertBorder");
            Ui<Button>("CpuRestore").Content = state == "original_already_inactive" ? "完成恢复" : "恢复电源方案";
            Visible("CpuRestore", ready);
            Ui<Button>("CpuRecoveryRetry").Style = StyleRes(ready ? "SmallPillButton" : "SmallPrimaryButton");
        }

        private void RenderRecovery()
        {
            var record = Pending;
            bool active = record != null;
            Visible("GpuRecoveryView", active);
            Visible("GpuNormalView", !active);
            var card = Ui<Border>("GpuCard");
            if (!active)
            {
                card.Background = Res("Surface");
                card.BorderBrush = Brushes.Transparent;
                currentGpuUuidFull = null;
                currentPstatesDetails = null;
                return;
            }

            string state = RecoveryState;
            string title, reason;
            switch (state)
            {
                case "ready_to_restore": title = IsAmd ? "显卡 · 可恢复原频率上限" : "显卡 · 可恢复原偏移"; reason = "当前读回值与上次应用值一致。"; break;
                case "original_already_present": title = IsAmd ? "显卡 · 原频率上限已生效" : "显卡 · 原偏移已生效"; reason = "可完成恢复并直接清理记录。"; break;
                case "driver_changed": title = "显卡 · 驱动已变化";
                    reason = "记录 " + Bridge.Text(record, "driver") + " · 当前 " + (Bridge.Text(Bridge.Object(ActiveGpuData, "observation"), "driver") ?? "未知"); break;
                case "offset_changed":
                case "clock_changed": title = IsAmd ? "显卡 · 频率上限已变化" : "显卡 · 偏移已变化"; reason = "当前设置与保存原值和上次应用值均不同。"; break;
                case "readback_unavailable": title = IsAmd ? "显卡 · 无法确认当前频率上限" : "显卡 · 无法确认当前偏移";
                    reason = Bridge.Text(ActiveGpuData, "observation_error") ?? Bridge.Text(Bridge.Object(ActiveGpuData, "observation"), IsAmd ? "clock_error" : "offset_error") ?? "请重新检测。"; break;
                case "original_outside_range": title = IsAmd ? "显卡 · 原频率超出范围" : "显卡 · 原偏移超出范围"; reason = "当前驱动无法按记录恢复原值。"; break;
                default: title = "显卡 · 暂无法恢复"; reason = "该设备和驱动组合暂不支持写入恢复。"; break;
            }
            if (state == "ready_to_restore" && !IsAmd && !GpuCurveSafe)
            {
                title = "显卡 · 暂停恢复";
                reason = GpuCurveIssue;
            }
            if (!Bridge.IsRecord(RecordId)) reason += " 旧版记录需用 CLI 处理。";

            bool ready = ReadyToRestore;
            currentGpuUuidFull = Bridge.Text(record, IsAmd ? "device_id" : "uuid");
            string gpuLabel = Selection == null ? "GPU" : Selection.Name;
            Text("RecoveryTitle", title);
            Ui<TextBlock>("RecoveryTitle").Foreground = Res(ready ? "Ink" : "Alert");
            Text("RecoveryDevice", gpuLabel + " · " + ShortId(currentGpuUuidFull));
            Ui<Button>("RecoveryDeviceButton").ToolTip = String.IsNullOrEmpty(currentGpuUuidFull)
                ? "无设备 ID" : "点击复制完整 ID：" + currentGpuUuidFull;
            Text("RecoveryOriginal", MHz(Bridge.Number(record, "original_mhz")));
            Text("RecoveryRequested", MHz(Bridge.Number(record, "requested_mhz")));
            Text("RecoveryCurrent", IsAmd ? MHz(Bridge.Number(AmdClock, "current_max_mhz")) : OffsetText(current.Gpu));
            Ui<TextBlock>("RecoveryCurrent").Foreground = Res(ready ? "Ink" : "Alert");
            Text("RecoveryReason", reason);
            card.Background = Res(ready ? "Surface" : "AlertSurface");
            card.BorderBrush = ready ? Brushes.Transparent : Res("AlertBorder");

            var values = IsAmd ? new object[0] : Offsets(current.Gpu);
            bool heterogeneous = values.Length > 0 && values.Any(value => !Object.Equals(Bridge.AsInt(value), Bridge.AsInt(values[0])));
            Visible("RecoveryPstatesButton", heterogeneous);
            if (heterogeneous)
            {
                var lines = new List<string>();
                for (int i = 0; i < values.Length; i += 4)
                {
                    var chunk = values.Skip(i).Take(4).Select((val, idx) => "P" + (i + idx) + ": " + MHz(Bridge.AsInt(val)));
                    lines.Add(String.Join("    ", chunk));
                }
                currentPstatesDetails = String.Join(Environment.NewLine, lines);
            }
            else
            {
                currentPstatesDetails = null;
            }

            Ui<Button>("GpuRestore").Content = state == "original_already_present" ? "完成恢复" : (IsAmd ? "恢复原上限" : "恢复原偏移");
            Visible("GpuRestore", ready);
            Ui<Button>("RecoveryRetry").Style = StyleRes(ready ? "SmallPillButton" : "SmallPrimaryButton");
        }

        private bool ReadNumber(string name, out int value)
        {
            return Int32.TryParse(Ui<TextBox>(name).Text, NumberStyles.AllowLeadingSign, CultureInfo.InvariantCulture, out value);
        }

        private bool CpuRequest(out int cap, out string arguments)
        {
            cap = 0;
            arguments = null;
            int input;
            if (!ReadNumber("CpuTarget", out input)) return false;
            if (Ui<ComboBox>("CpuMode").SelectedIndex != 1)
            {
                if (input < 100 || input > 64000) return false;
                cap = input; arguments = "cpu apply " + Bridge.Number(input); return true;
            }
            int reference;
            if (input < 1 || input > 100 || !ReadNumber("CpuBase", out reference) || reference < 100 || reference > 64000) return false;
            cap = input * reference / 100;
            if (cap < 100) return false;
            arguments = "cpu apply " + Bridge.Number(input) + "% --base-mhz " + Bridge.Number(reference);
            return true;
        }

        private bool GpuRequest(out int value)
        {
            if (!ReadNumber("GpuTarget", out value)) return false;
            return IsAmd ? AmdClockInRange(value) : OffsetInRange(value);
        }

        private bool AmdClockInRange(int clock)
        {
            Data range = AmdClock;
            if (range == null || clock <= 0) return false;
            int? min = Bridge.Number(range, "minimum_mhz");
            int? max = Bridge.Number(range, "maximum_mhz");
            if (!min.HasValue || !max.HasValue || clock < min.Value || clock > max.Value) return false;
            int step = Bridge.Number(range, "step_mhz") ?? 1;
            return step <= 1 || (clock - min.Value) % step == 0;
        }

        private bool OffsetInRange(int offset)
        {
            Data range = Bridge.Object(Bridge.Object(current.Gpu, "observation"), "offsets");
            return offset < 0 && offset >= Bridge.Number(range, "minimum_mhz")
                && offset <= Bridge.Number(range, "maximum_mhz");
        }

        private void Controls()
        {
            if (closing || rendering) return;
            Shown("BusyIndicator", busy);
            bool percent = Ui<ComboBox>("CpuMode").SelectedIndex == 1;
            Visible("BaseRow", percent);
            int target; string arguments;
            bool cpuInput = CpuRequest(out target, out arguments);
            Text("CpuPreview", !administrator ? "需管理员权限写入" :
                cpuInput ? "将请求 " + MHz(target) + " 上限" :
                (percent ? "输入 1–100 与参考 MHz" : "输入 100–64000 MHz"));
            var choice = Selection;
            bool sameGpu = choice != null && choice.Uuid == current.GpuUuid;
            bool verified = GpuVerified;
            bool uniform = IsAmd ? AmdClock != null : UniformReadable;
            bool gpuInput = GpuRequest(out target);
            Text("GpuPreview", !verified ? "当前显卡或驱动不支持频率控制" :
                Pending != null ? "存在待恢复记录，请先在下方处理" :
                !uniform ? (IsAmd ? "无法读取当前频率上限" : "P-state 偏移不一致或不可读") :
                !GpuCurveSafe ? GpuCurveIssue :
                !administrator ? "需管理员权限写入" :
                !gpuInput ? (IsAmd ? "输入驱动范围与步进内的正整数 MHz" : "输入驱动范围内的负整数") :
                (IsAmd ? "设置最大核心频率硬上限" : "实际频率随负载变化"));
            Enabled("RefreshButton", !busy);
            Enabled("GpuPicker", !busy && homeGpuUuid == null);
            Enabled("GpuLookup", !busy && homeGpuUuid == null && Bridge.IsGpuId(Ui<TextBox>("GpuUuid").Text.Trim()));
            Enabled("CpuApply", !busy && administrator && current.Cpu != null && current.CpuError == null && !CpuPending && cpuInput);
            Enabled("CpuRestore", !busy && CpuPending && CpuReadyToRestore
                && Bridge.IsRecord(Bridge.Text(CpuRecord, "clockcap_scheme")));
            Enabled("CpuRecoveryRetry", !busy);
            Enabled("GpuApply", !busy && administrator && sameGpu && verified && GpuCurveSafe && uniform && gpuInput && Pending == null);
            Enabled("GpuRestore", !busy && sameGpu && ReadyToRestore && Bridge.IsRecord(RecordId)
                && (administrator || RecoveryState == "original_already_present"));
            Enabled("GpuDismiss", !busy && sameGpu && Pending != null && Bridge.IsRecord(RecordId));
            Enabled("RecoveryRetry", !busy);
            UpdateHome();
        }

        private bool GpuVerified
        {
            get
            {
                return IsAmd
                    ? Bridge.Flag(Bridge.Object(current.AmdGpu, "observation"), "can_write_clock")
                    : Bridge.Flag(Bridge.Object(current.Gpu, "observation"), "offset_write_verified");
            }
        }

        private bool GpuCurveSafe
        {
            get
            {
                if (!gpuStatusCurrent) return false;
                if (IsAmd) return AmdClock != null && Bridge.Flag(AmdClock, "is_at_factory");
                return current.GpuCurve != null && !Bridge.Flag(current.GpuCurve, "conflict")
                    && Bridge.Text(current.GpuCurve, "error") == null;
            }
        }

        private string GpuCurveIssue
        {
            get
            {
                if (IsAmd) return "检测到自定义调校或非出厂状态，显卡控制已禁用";
                if (gpuStatusCurrent && Bridge.Flag(current.GpuCurve, "conflict"))
                {
                    int? afterburner = Bridge.Number(current.GpuCurve, "afterburner_mhz");
                    int? driver = Bridge.Number(current.GpuCurve, "driver_mhz");
                    if (afterburner.HasValue && driver.HasValue)
                        return "显卡控制已禁用 · Afterburner " + MHz(afterburner) + " · 驱动曲线 " + MHz(driver);
                    return "检测到自定义曲线，显卡控制已禁用";
                }
                return "无法确认显卡曲线，显卡控制已禁用";
            }
        }

        private bool UniformReadable
        {
            get
            {
                var offsets = Offsets(current.Gpu);
                int? first = offsets.Length == 16 ? Bridge.AsInt(offsets[0]) : null;
                return first.HasValue && offsets.All(value => Bridge.AsInt(value) == first);
            }
        }

        private bool CpuReadable { get { return current.Cpu != null && current.CpuError == null; } }
        private bool GpuReadable
        {
            get
            {
                if (IsAmd) return current.AmdGpu != null && current.AmdGpuError == null && AmdClock != null;
                return current.Gpu != null && current.GpuError == null && UniformReadable;
            }
        }
        private bool HomeGpuPending { get { return Pending != null || homeGpuUuid != null; } }
        private bool HomePending { get { return CpuPending || (HomeGpuPending && (IsAmd || GpuCurveSafe || ReadyToRestore)); } }
        private bool HomeCpuSelected { get { return Ui<CheckBox>("HomeCpuCheck").IsChecked == true; } }
        private bool HomeGpuSelected { get { return !HomeGpuPending && GpuCurveSafe
            && Ui<CheckBox>("HomeGpuCheck").IsChecked == true && Percent("HomeGpuPercent") < 100; } }

        private int Percent(string name) { return (int)Ui<Slider>(name).Value; }

        private int? CpuReference
        {
            get
            {
                var cpu = Bridge.Object(current.Probe, "cpu");
                int? turbo = Bridge.Number(cpu, "max_turbo_mhz");
                if (turbo.HasValue && turbo.Value >= 100 && turbo.Value <= 64000) return turbo;
                return Bridge.Number(cpu, "maximum_mhz");
            }
        }

        private int? GpuReference
        {
            get
            {
                if (!GpuCurveSafe) return null;
                if (IsAmd) return Bridge.Number(AmdClock, "current_max_mhz");
                int? curve = Bridge.Number(current.GpuCurve, "driver_mhz");
                if (curve.HasValue) return curve;
                int manual;
                return homeGpuBaseUuid == current.GpuUuid && ReadNumber("HomeGpuBase", out manual)
                    && manual >= 100 && manual <= 4000 ? (int?)manual : null;
            }
        }

        private int AmdTargetClock
        {
            get
            {
                int percent = Percent("HomeGpuPercent");
                int? reference = GpuReference;
                if (!reference.HasValue || reference.Value <= 0) return 0;
                int raw = reference.Value * percent / 100;
                int min = Bridge.Number(AmdClock, "minimum_mhz") ?? 0;
                int step = Bridge.Number(AmdClock, "step_mhz") ?? 1;
                if (step > 1 && raw >= min) raw = min + ((raw - min) / step) * step;
                return raw;
            }
        }

        private int GpuReduction
        {
            get
            {
                int percent = Percent("HomeGpuPercent");
                if (percent >= 100) return 0;
                int? reference = GpuReference;
                if (!reference.HasValue || reference.Value < 100 || reference.Value > 64000) return 0;
                return reference.Value * (100 - percent) / 100;
            }
        }

        private static string TierLabel(int percent)
        {
            if (percent >= 95) return "微调降噪";
            if (percent >= 85) return "轻度降温";
            if (percent >= 75) return "均衡静音";
            return "深度省电";
        }

        private bool CanStartHome
        {
            get
            {
                var choice = Selection;
                int percent = Percent("HomeCpuPercent");
                int? reference = CpuReference;
                return administrator && !HomePending && (HomeCpuSelected || HomeGpuSelected)
                    && (!HomeCpuSelected || (CpuReadable && reference >= 100 && reference <= 64000
                        && reference * percent / 100 >= 100))
                    && (!HomeGpuSelected || (choice != null && choice.Uuid == current.GpuUuid && GpuReadable
                        && GpuVerified && (IsAmd ? AmdClockInRange(AmdTargetClock) : OffsetInRange(-GpuReduction))));
            }
        }

        private void UpdateHome()
        {
            bool pending = HomePending;
            bool cpuChosen = HomeCpuSelected;
            bool gpuChosen = Ui<CheckBox>("HomeGpuCheck").IsChecked == true;
            int cpuPercent = Percent("HomeCpuPercent"), gpuPercent = Percent("HomeGpuPercent");
            int reduction = GpuReduction;
            bool cpuActive = CpuState == "ready_to_restore";
            bool gpuActive = RecoveryState == "ready_to_restore";
            bool recoveryRequired = pending && ((CpuPending && !cpuActive)
                || (Pending != null && !ReadyToRestore) || (homeGpuUuid != null && Pending == null));
            bool canRestore = Ui<Button>("CpuRestore").IsEnabled || Ui<Button>("GpuRestore").IsEnabled;
            bool editable = !busy && !pending;

            // CPU 正常卡：纯百分比 + 人话档位（零 MHz 术语）
            var cpuVal = Ui<TextBlock>("HomeCpuPercentText");
            cpuVal.Text = cpuChosen ? cpuPercent + "%" : "不限制";
            cpuVal.FontSize = cpuChosen ? 36 : 24;
            cpuVal.Foreground = Res(cpuActive ? "Active" : cpuChosen ? "Ink" : "Muted");
            Text("HomeCpuHint", !CpuReadable ? "状态暂不可用" :
                !cpuChosen ? "已关闭" :
                cpuPercent == 100 ? "保持满速" : TierLabel(cpuPercent));
            Text("HomeCpuState", CpuPending ? (cpuActive ? "限速中" : "待恢复") :
                CpuReadable ? "自动适配处理器频率" : "无法读取处理器状态");
            Shown("CpuControlSlot", cpuChosen);
            Ui<Slider>("HomeCpuPercent").BorderBrush = Res(cpuActive ? "Active" : "Accent");

            // GPU 正常卡：纯百分比 + 人话档位（零参考频率框与专业术语）
            var gpuVal = Ui<TextBlock>("HomeGpuPercentText");
            bool gpuReady = GpuVerified && GpuReadable && GpuCurveSafe;
            bool needsReference = !IsAmd && gpuReady && !Bridge.Number(current.GpuCurve, "driver_mhz").HasValue;
            bool gpuOutOfRange = gpuChosen && gpuReady && gpuPercent < 100
                && (IsAmd ? !AmdClockInRange(AmdTargetClock) : (reduction > 0 && !OffsetInRange(-reduction)));
            gpuVal.Text = gpuChosen && gpuReady ? gpuPercent + "%" : "不限制";
            gpuVal.FontSize = gpuChosen && gpuReady ? 36 : 24;
            gpuVal.Foreground = Res(gpuActive ? "Active" : gpuChosen && gpuReady ? "Ink" : "Muted");
            if (!gpuChosen || !gpuReady)
            {
                Text("HomeGpuHint", !GpuVerified ? "暂不支持" : gpuReady ? "已关闭" : "状态暂不可用");
            }
            else
            {
                Text("HomeGpuHint", !GpuVerified ? "暂不支持" :
                    !gpuReady ? "状态暂不可用" :
                    gpuPercent == 100 ? "保持满速" :
                    gpuOutOfRange ? "超出允许范围" : TierLabel(gpuPercent));
            }
            var gpuState = Ui<TextBlock>("HomeGpuState");
            if (GpuVerified && !GpuCurveSafe)
            {
                gpuState.Text = GpuCurveIssue;
                gpuState.Foreground = Res("Alert");
            }
            else if (Pending != null)
            {
                gpuState.Text = gpuActive ? "限速中" : "待恢复";
                gpuState.Foreground = Res(gpuActive ? "Active" : "Alert");
            }
            else
            {
                gpuState.Text = !gpuReady ? "当前显卡状态不可用于调节"
                    : needsReference && !GpuReference.HasValue ? "曲线无平台，可填写参考频率（MHz）"
                    : IsAmd ? (gpuChosen && gpuPercent < 100 ? "目标最大频率 " + MHz(AmdTargetClock) : "按出厂最大频率换算上限")
                    : gpuChosen && reduction > 0 ? "预计降低 " + MHz(reduction) : "按曲线平台换算频率";
                gpuState.Foreground = Res("Muted");
            }
            Shown("GpuControlSlot", gpuChosen && gpuReady);
            Visible("HomeGpuBase", needsReference);
            Ui<Slider>("HomeGpuPercent").BorderBrush = Res(gpuActive ? "Active" : "Accent");

            Enabled("HomeCpuCheck", editable);
            Enabled("HomeGpuCheck", editable && !HomeGpuPending && gpuReady);
            Enabled("HomeCpuPercent", editable && cpuChosen);
            Enabled("HomeGpuPercent", editable && !HomeGpuPending && gpuChosen && gpuReady);
            Enabled("HomeGpuBase", editable && !HomeGpuPending && gpuChosen && needsReference);

            // 顶部状态行与主动作按钮（高级设置页隐藏冲突的首页主按钮，保持单页单一视觉焦点）
            bool advancedOpen = Ui<FrameworkElement>("AdvancedView").Visibility == Visibility.Visible;
            Shown("HomeAction", !advancedOpen);
            if (advancedOpen)
            {
                Text("HomeTitle", "高级设置");
                Ui<TextBlock>("HomeTitle").Foreground = Res("Ink");
                Text("HomeHint", busy ? "正在读取或验证硬件状态，请稍候"
                    : recoveryRequired ? "存在待恢复项 · 返回首页核对处理"
                    : pending ? "当前限速中 · 返回首页可一键关闭"
                    : "单设备精确调节与系统偏好");
                return;
            }

            string title = busy ? "正在处理…" : recoveryRequired ? "待恢复" :
                pending ? "限速中" : !CpuReadable ? "状态暂不可用" : "未启用";
            Text("HomeTitle", title);
            Ui<TextBlock>("HomeTitle").Foreground = Res(
                !busy && recoveryRequired ? "Alert" : !busy && pending ? "Active" : "Ink");

            if (busy)
                Text("HomeHint", "正在读取或验证硬件状态，请稍候");
            else if (recoveryRequired)
                Text("HomeHint", canRestore ? "存在可恢复项与冲突项，请核对下方卡片" : "检测到恢复冲突，请在下方卡片核对处理");
            else if (pending)
                Text("HomeHint", "关闭限速将自动恢复已记录的原设置");
            else if (!administrator)
                Text("HomeHint", "当前为只读模式，以管理员身份重启后可启动限速");
            else
                Text("HomeHint", "已就绪 · 选择设备后启动限速");

            var action = Ui<Button>("HomeAction");
            if (!administrator && !pending)
            {
                action.Content = "管理员重启";
                action.Style = StyleRes("PrimaryButton");
                Enabled("HomeAction", !busy);
            }
            else if (recoveryRequired)
            {
                action.Content = canRestore ? "恢复可用项" : "重新检测";
                action.Style = StyleRes("PrimaryButton");
                Enabled("HomeAction", !busy);
            }
            else if (pending)
            {
                action.Content = "关闭限速";
                action.Style = StyleRes("PillButton");
                Enabled("HomeAction", !busy && canRestore);
            }
            else
            {
                action.Content = "启动限速";
                action.Style = StyleRes("PrimaryButton");
                Enabled("HomeAction", !busy && CanStartHome);
            }
        }

        private async Task HomeAction()
        {
            if (busy || closing) return;
            if (!administrator && !HomePending)
            {
                RestartAsAdministrator();
                return;
            }
            bool restore = HomePending;
            bool canRestore = Ui<Button>("CpuRestore").IsEnabled || Ui<Button>("GpuRestore").IsEnabled;
            if (restore && !canRestore)
            {
                await Refresh(true);
                return;
            }

            var operations = new List<Operation>();
            string gpuUuid = Selection == null ? null : Selection.Uuid;
            bool adjustGpu = HomeGpuSelected;
            var summary = new List<string>();
            if (restore)
            {
                if (Ui<Button>("CpuRestore").IsEnabled)
                {
                    var operation = CpuRestoreOperation();
                    if (operation != null) { operations.Add(operation); summary.Add("恢复处理器原设置"); }
                }
                if (Ui<Button>("GpuRestore").IsEnabled)
                {
                    var operation = GpuRestoreOperation();
                    if (operation != null) { operations.Add(operation); summary.Add("恢复 " + Selection.Name + " 原设置"); }
                }
            }
            else
            {
                if (!CanStartHome) return;
                if (HomeCpuSelected)
                {
                    int percent = Percent("HomeCpuPercent"), reference = CpuReference.Value;
                    int target = reference * percent / 100;
                    operations.Add(CpuApplyOperation("cpu apply " + Bridge.Number(percent) + "% --base-mhz " + Bridge.Number(reference), target));
                    summary.Add("处理器 · 性能保留 " + percent + "%（" + TierLabel(percent) + "）");
                }
                if (adjustGpu)
                {
                    int gpuPercent = Percent("HomeGpuPercent");
                    if (IsAmd)
                    {
                        int targetClock = AmdTargetClock;
                        operations.Add(GpuApplyOperation(gpuUuid, targetClock));
                        summary.Add("显卡 · 频率保留 " + gpuPercent + "% · 目标上限 " + MHz(targetClock));
                    }
                    else
                    {
                        operations.Add(GpuApplyOperation(gpuUuid, -GpuReduction));
                        summary.Add("显卡 · 频率保留 " + gpuPercent + "% · 请求降低 " + MHz(GpuReduction));
                    }
                }
            }
            if (operations.Count == 0) return;
            string title = restore ? "确认恢复所列设备" : "确认启动限速";
            string confirmLabel = restore ? "确认恢复" : "启动限速";
            if (!AppDialog.Confirm(window, title, String.Join(Environment.NewLine, summary), confirmLabel, "取消", false)) return;
            if (!restore && adjustGpu) homeGpuUuid = gpuUuid;
            await Execute(operations, gpuUuid, restore);
        }

        private async Task ApplyCpu()
        {
            int target; string arguments;
            if (CpuRequest(out target, out arguments)) await Execute(CpuApplyOperation(arguments, target));
        }

        private static Operation CpuApplyOperation(string arguments, int target)
        {
            return new Operation(arguments, report => {
                var recovery = Bridge.Object(report.Cpu, "recovery");
                var limits = Bridge.Array(report.Cpu, "frequency_classes").OfType<Data>().ToArray();
                return report.CpuError == null && Bridge.Flag(recovery, "clockcap_scheme_active")
                    && Bridge.Number(recovery, "requested_mhz") == target && limits.Length > 0
                    && limits.All(row => Bridge.Number(row, "ac_mhz") == target && Bridge.Number(row, "dc_mhz") == target)
                    ? "已确认处理器上限 " + MHz(target) : null;
            });
        }

        private async Task RestoreCpu()
        {
            var operation = CpuRestoreOperation();
            if (operation != null) await Execute(operation);
        }

        private Operation CpuRestoreOperation()
        {
            var record = CpuRecord;
            string temporary = Bridge.Text(record, "clockcap_scheme");
            string original = Bridge.Text(record, "original_scheme");
            if (!Bridge.IsRecord(temporary) || !Bridge.IsRecord(original)) return null;
            return new Operation("cpu restore --if-scheme " + temporary, report => {
                if (report.CpuError != null || Bridge.Object(report.Cpu, "recovery") != null) return null;
                string active = Bridge.Text(report.Cpu, "active_scheme");
                if (String.Equals(active, original, StringComparison.OrdinalIgnoreCase)) return "已恢复处理器原电源方案";
                if (Bridge.IsRecord(active) && !String.Equals(active, temporary, StringComparison.OrdinalIgnoreCase))
                    return "已保留当前电源方案并清理 ClockCap 记录";
                return null;
            });
        }

        private async Task ApplyGpu()
        {
            GpuChoice choice = Selection; int target;
            if (Ui<Button>("GpuApply").IsEnabled && choice != null && GpuRequest(out target))
                await Execute(GpuApplyOperation(choice.Uuid, target));
        }

        private static Operation GpuApplyOperation(string uuid, int target)
        {
            if (Bridge.IsAmdId(uuid))
            {
                return new Operation("gpu amd apply " + uuid + " " + Bridge.Number(target),
                    report => {
                        if (report.AmdGpuError != null || report.GpuUuid != uuid) return null;
                        int? currentMax = Bridge.Number(Bridge.Object(Bridge.Object(report.AmdGpu, "observation"), "clock"), "current_max_mhz");
                        if (currentMax != target) return null;
                        var rec = Bridge.Object(report.AmdGpu, "recovery");
                        return rec == null || Bridge.Number(rec, "requested_mhz") == target
                            ? "已确认显卡上限 " + MHz(target) : null;
                    });
            }
            return new Operation("gpu offset apply " + uuid + " " + Bridge.Number(target),
                report => report.GpuError == null && report.GpuUuid == uuid && Uniform(report.Gpu, target)
                    && Bridge.Number(Bridge.Object(report.Gpu, "recovery"), "requested_mhz") == target
                    ? "已确认显卡偏移 " + MHz(target) : null);
        }

        private async Task RestoreGpu()
        {
            var operation = GpuRestoreOperation();
            if (operation != null) await Execute(operation);
        }

        private Operation GpuRestoreOperation()
        {
            GpuChoice choice = Selection; string record = RecordId; int? original = Bridge.Number(Pending, "original_mhz");
            if (choice == null || !Bridge.IsRecord(record) || !original.HasValue || !ReadyToRestore) return null;
            string uuid = choice.Uuid;
            if (Bridge.IsAmdId(uuid))
            {
                return new Operation("gpu amd restore " + uuid + " --if-record " + record,
                    report => report.AmdGpuError == null && report.GpuUuid == uuid
                        && Bridge.Number(Bridge.Object(Bridge.Object(report.AmdGpu, "observation"), "clock"), "current_max_mhz") == original.Value
                        && Bridge.Object(report.AmdGpu, "recovery") == null ? "已恢复显卡原设置" : null);
            }
            return new Operation("gpu offset restore " + uuid + " --if-record " + record,
                report => report.GpuError == null && report.GpuUuid == uuid && Uniform(report.Gpu, original.Value)
                    && Bridge.Object(report.Gpu, "recovery") == null ? "已恢复显卡原设置" : null);
        }

        private async Task DismissGpu()
        {
            GpuChoice choice = Selection; Data recovery = Pending; string record = RecordId;
            if (busy || closing || choice == null || recovery == null || !Bridge.IsRecord(record)) return;
            bool amd = Bridge.IsAmdId(choice.Uuid);
            string currentText = amd ? MHz(Bridge.Number(AmdClock, "current_max_mhz")) : OffsetText(current.Gpu);
            string details = choice.Label + "\n原值 " + MHz(Bridge.Number(recovery, "original_mhz"))
                + "\n上次应用 " + MHz(Bridge.Number(recovery, "requested_mhz")) + "\n当前 " + currentText
                + "\n\n结束后会清除这张显卡的恢复记录，保留显卡当前设置。";
            bool confirmed;
            busy = true;
            try
            {
                confirmed = AppDialog.Confirm(window, "结束 GPU 恢复", details, "结束恢复", "取消", true);
            }
            finally { busy = false; }
            if (!confirmed) return;
            string cmd = (amd ? "gpu amd dismiss " : "gpu offset dismiss ") + choice.Uuid + " --confirm --if-record " + record;
            await Execute(new Operation(cmd,
                report => (amd ? report.AmdGpu : report.Gpu) != null && report.GpuUuid == choice.Uuid
                    && Bridge.Object(amd ? report.AmdGpu : report.Gpu, "recovery") == null ? "已结束恢复，保留当前设置" : null));
        }

        private void ReleaseHomeGpuIfClear()
        {
            if (homeGpuUuid != null && current.GpuUuid == homeGpuUuid && ActiveGpuData != null
                && ActiveGpuError == null && Pending == null) homeGpuUuid = null;
        }

        private Task Execute(Operation operation)
        {
            var selected = Selection;
            return Execute(new[] { operation }, selected == null ? null : selected.Uuid, false);
        }

        private async Task Execute(IEnumerable<Operation> operations, string gpuUuid, bool continueAfterFailure)
        {
            if (busy || closing) return;
            busy = true;
            Text("StatusLine", "正在执行操作并重新读取状态…");
            Controls();
            var results = new List<string>();
            try
            {
                foreach (var operation in operations)
                {
                    string error = await Task.Run(() => {
                        try { Bridge.Run(operation.Arguments, false); return null; }
                        catch (Exception failure) { return failure.Message; }
                    });
                    current = await Task.Run(() => Snapshot.Query(gpuUuid));
                    gpuStatusCurrent = true;
                    string confirmation = error == null ? operation.Confirm(current) : null;
                    results.Add(confirmation ?? (error == null ? "当前读回尚无法确认预期结果" : error));
                    if (confirmation == null && !continueAfterFailure) break;
                }
                ReleaseHomeGpuIfClear();
                notice = String.Join(" · ", results);
                if (!closing) Render();
            }
            catch (Exception error)
            {
                gpuStatusCurrent = false;
                CrashLog.Write("operation readback error " + error);
                notice = "操作后读回失败 · " + error.Message;
                if (!closing) Render();
            }
            finally
            {
                busy = false;
                if (!closing) Controls();
            }
        }
    }
}
