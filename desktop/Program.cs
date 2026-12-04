using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Security.Principal;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Markup;
using System.Windows.Media;
using System.Windows.Threading;

namespace ClockCapDesktop
{
    using Data = Dictionary<string, object>;

    internal static class CrashLog
    {
        internal static readonly string File = System.IO.Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "ClockCap", "desktop.log");

        internal static void Write(string message)
        {
            try
            {
                Directory.CreateDirectory(System.IO.Path.GetDirectoryName(File));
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
        private static int Main()
        {
            RenderOptions.ProcessRenderMode = RenderMode.SoftwareOnly;
            CrashLog.Write("start render=" + RenderOptions.ProcessRenderMode);
            try
            {
                var app = new Application();
                app.ShutdownMode = ShutdownMode.OnMainWindowClose;
                app.DispatcherUnhandledException += (sender, args) =>
                {
                    CrashLog.Write("dispatcher " + args.Exception);
                    MessageBox.Show(args.Exception.Message, "ClockCap 发生错误", MessageBoxButton.OK, MessageBoxImage.Error);
                    args.Handled = true;
                };
                app.Resources.MergedDictionaries.Add((ResourceDictionary)Load("Theme.xaml"));
                var window = (Window)Load("MainWindow.xaml");
                window.Closed += (sender, args) => CrashLog.Write("window closed");
                new Dashboard(window).Attach();
                return app.Run(window);
            }
            catch (Exception error)
            {
                CrashLog.Write("startup " + error);
                MessageBox.Show(error.Message, "ClockCap 启动失败", MessageBoxButton.OK, MessageBoxImage.Error);
                return 1;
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
    }

    internal sealed class GpuChoice
    {
        internal string Uuid;
        internal string Name;
        public string Label { get { return Name + " · " + Uuid.Substring(Uuid.Length - 8); } }
    }

    internal sealed class Snapshot
    {
        internal Data Probe;
        internal Data Cpu;
        internal Data Gpu;
        internal string GpuUuid;
        internal string ProbeError;
        internal string CpuError;
        internal string GpuError;

        private static Data Read(string args, string kind, out string error)
        {
            try { error = null; return Bridge.Read(args, kind); }
            catch (Exception failure) { error = failure.Message; return null; }
        }

        internal static Snapshot Query(string selected)
        {
            var snapshot = new Snapshot();
            Data report = Read(
                Bridge.IsUuid(selected) ? "dashboard --json --gpu " + selected : "dashboard --json",
                "dashboard",
                out snapshot.ProbeError);
            if (report == null) return snapshot;
            snapshot.Probe = Bridge.Object(report, "probe");
            snapshot.ProbeError = snapshot.Probe == null ? "桌面界面无法读取探测结果。" : null;
            snapshot.Cpu = Section(report, "cpu", "cpu_status", out snapshot.CpuError);
            snapshot.GpuUuid = Bridge.Text(report, "gpu_uuid");
            if (!Bridge.IsUuid(snapshot.GpuUuid)) snapshot.GpuUuid = selected;
            snapshot.Gpu = Section(report, "gpu", "gpu_offset_status", out snapshot.GpuError);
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
                error = Bridge.Text(section, "error") ?? "ClockCap 命令失败。";
            return section;
        }
    }

    internal sealed class Dashboard
    {
        private readonly Window window;
        private readonly bool administrator;
        private Snapshot current = new Snapshot();
        private bool busy;
        private bool rendering;
        private bool closing;
        private string notice;

        internal Dashboard(Window window)
        {
            this.window = window;
            using (var identity = WindowsIdentity.GetCurrent())
                administrator = new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator);
        }

        private T Ui<T>(string name) where T : FrameworkElement { return (T)window.FindName(name); }
        private void Text(string name, string text) { Ui<TextBlock>(name).Text = text; }
        private void Visible(string name, bool visible) { Ui<FrameworkElement>(name).Visibility = visible ? Visibility.Visible : Visibility.Collapsed; }
        private void Enabled(string name, bool value) { Ui<FrameworkElement>(name).IsEnabled = value; }
        private GpuChoice Selection { get { return Ui<ComboBox>("GpuPicker").SelectedItem as GpuChoice; } }
        private Data Pending { get { return Bridge.Object(current.Gpu, "recovery"); } }
        private string RecoveryState { get { return Bridge.Text(Pending, "state"); } }
        private string RecordId { get { return Bridge.Text(Pending, "id"); } }
        private bool ReadyToRestore { get { return RecoveryState == "ready_to_restore" || RecoveryState == "original_already_present"; } }
        private Data CpuRecord { get { return Bridge.Object(current.Cpu, "recovery"); } }
        private bool CpuPending { get { return CpuRecord != null; } }
        private string CpuState { get { return Bridge.Text(CpuRecord, "state"); } }
        private bool CpuReadyToRestore { get { return CpuState == "ready_to_restore" || CpuState == "original_already_inactive"; } }

        internal void Attach()
        {
            window.Loaded += async (sender, args) => { CrashLog.Write("loaded"); await Refresh(true); };
            window.Closed += (sender, args) => { closing = true; };
            Ui<Button>("RefreshButton").Click += async (sender, args) => await Refresh(true);
            Ui<Button>("RecoveryRetry").Click += async (sender, args) => await Refresh(true);
            Ui<ComboBox>("GpuPicker").SelectionChanged += async (sender, args) => {
                if (rendering || busy) return;
                var selected = Selection;
                string uuid = selected == null ? null : selected.Uuid;
                if (uuid == current.GpuUuid) return;
                await Refresh(true);
            };
            Ui<ComboBox>("CpuMode").SelectionChanged += (sender, args) => Controls();
            foreach (string field in new[] { "CpuTarget", "CpuBase", "GpuTarget", "GpuUuid" })
                Ui<TextBox>(field).TextChanged += (sender, args) => Controls();
            Ui<Button>("GpuLookup").Click += async (sender, args) => {
                string requested = Ui<TextBox>("GpuUuid").Text.Trim();
                if (Bridge.IsUuid(requested)) await Refresh(true, requested);
            };
            Ui<Button>("CpuRecoveryRetry").Click += async (sender, args) => await Refresh(true);
            Ui<Button>("CpuApply").Click += async (sender, args) => await ApplyCpu();
            Ui<Button>("CpuRestore").Click += async (sender, args) => await RestoreCpu();
            Ui<Button>("GpuApply").Click += async (sender, args) => await ApplyGpu();
            Ui<Button>("GpuRestore").Click += async (sender, args) => await RestoreGpu();
            Ui<Button>("GpuDismiss").Click += async (sender, args) => await DismissGpu();
        }

        private async Task Refresh(bool manual, string requestedGpu = null)
        {
            if (busy || closing) return;
            var selected = Selection;
            string uuid = requestedGpu ?? (selected == null ? null : selected.Uuid);
            busy = true;
            notice = null;
            CrashLog.Write("refresh " + (uuid ?? "-"));
            if (manual) Text("StatusLine", "正在读取硬件状态…");
            Controls();
            try
            {
                current = await Task.Run(() => Snapshot.Query(uuid));
                if (!closing) Render();
                CrashLog.Write("refresh done");
            }
            catch (Exception error)
            {
                CrashLog.Write("refresh error " + error);
                notice = "刷新失败 · " + error.Message;
                if (!closing) Text("StatusLine", notice);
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
                if (previous != null && choices.All(choice => choice.Uuid != previous.Uuid)) choices.Add(previous);
                if (Bridge.IsUuid(current.GpuUuid) && choices.All(choice => choice.Uuid != current.GpuUuid))
                    choices.Add(new GpuChoice { Uuid = current.GpuUuid,
                        Name = Bridge.Text(Bridge.Object(current.Gpu, "observation"), "model") ?? "手动查询 GPU" });
                var picker = Ui<ComboBox>("GpuPicker");
                var old = picker.ItemsSource as IEnumerable<GpuChoice>;
                if (old == null || !old.Select(choice => choice.Uuid).SequenceEqual(choices.Select(choice => choice.Uuid)))
                    picker.ItemsSource = choices;
                picker.SelectedItem = ((IEnumerable<GpuChoice>)picker.ItemsSource).FirstOrDefault(choice => choice.Uuid == current.GpuUuid);

                var cpu = Bridge.Object(current.Probe, "cpu");
                Text("CpuName", Bridge.Text(cpu, "name") ?? "CPU");
                Text("CpuReading", Range(Bridge.Number(cpu, "minimum_mhz"), Bridge.Number(cpu, "maximum_mhz")));
                var limits = Bridge.Array(current.Cpu, "frequency_classes");
                Text("CpuPolicy", current.CpuError != null ? "无法读取电源方案。" :
                    String.Join("  ·  ", limits.Select((row, i) => row as Data == null ? "类别 " + i + " 不可用"
                        : "类别 " + i + " · AC " + Cap(Bridge.Number(row as Data, "ac_mhz"))
                            + " / DC " + Cap(Bridge.Number(row as Data, "dc_mhz")))));

                var measured = Bridge.Array(current.Probe, "nvidia_gpus").Select(entry => entry as Data)
                    .FirstOrDefault(entry => Bridge.Text(entry, "uuid") == current.GpuUuid);
                Text("GpuReading", MHz(Bridge.Number(measured, "core_mhz")));
                var observation = Bridge.Object(current.Gpu, "observation");
                var gpuError = current.GpuError ?? Bridge.Text(current.Gpu, "observation_error") ?? Bridge.Text(observation, "offset_error");
                var discoveryError = current.ProbeError ?? Bridge.Text(current.Probe, "nvidia_error");
                Visible("GpuLookupRow", discoveryError != null || Bridge.Array(current.Probe, "nvidia_gpus").Length == 0);
                Text("GpuPolicy", Selection == null ? "未发现可查询的 NVIDIA 显卡。" :
                    "驱动 " + (Bridge.Text(observation, "driver") ?? Bridge.Text(measured, "driver") ?? "—")
                    + "  ·  当前偏移 " + OffsetText(current.Gpu) + (gpuError == null ? "" : "\n偏移读回不可用。"));
                RenderCpuRecovery();
                RenderRecovery();
                string readFailure = current.CpuError ?? gpuError ?? discoveryError;
                Text("StatusLine", notice ?? (readFailure != null ? "部分状态读取失败 · " + readFailure :
                    "已读取硬件状态 · " + DateTime.Now.ToString("HH:mm:ss")));
            }
            finally { rendering = false; }
        }

        private static string MHz(int? value) { return value.HasValue ? Bridge.Number(value.Value) + " MHz" : "—"; }
        private static string Cap(int? value) { return value == 0 ? "未设上限" : MHz(value); }
        private static string Range(int? min, int? max)
        {
            return !min.HasValue || min == max ? MHz(max) : Bridge.Number(min.Value) + "–" + MHz(max);
        }
        private static object[] Offsets(Data gpu) {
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
            if (values.Length == 0) return "暂无法读取";
            if (values.All(value => Object.Equals(Bridge.AsInt(value), Bridge.AsInt(values[0])))) return MHz(Bridge.AsInt(values[0]));
            return "各 P-state 数值不同";
        }

        private void RenderCpuRecovery()
        {
            var record = CpuRecord;
            Visible("CpuRecoveryPanel", record != null);
            if (record == null) return;
            string state = CpuState;
            string title, reason;
            switch (state)
            {
                case "ready_to_restore":
                    title = "可以恢复原电源方案";
                    reason = "当前正在使用 ClockCap 临时方案。";
                    break;
                case "original_already_inactive":
                    title = "已改用其他电源方案";
                    reason = "可以完成恢复并清理 ClockCap 记录，保留当前方案。";
                    break;
                case "original_missing":
                    title = "原电源方案已不存在";
                    reason = "请在 Windows 中改选其他电源方案后再完成恢复。ClockCap 临时方案仍处于活动状态。";
                    break;
                default:
                    title = "当前电源方案暂无法恢复";
                    reason = "请重新检测后再选择操作。";
                    break;
            }
            Text("CpuRecoveryTitle", title);
            Text("CpuRecoveryDevice", "活动方案 " + (Bridge.Text(current.Cpu, "active_scheme") ?? "—"));
            Text("CpuRecoveryOriginal", Bridge.Text(record, "original_scheme") ?? "—");
            Text("CpuRecoveryTemporary", Bridge.Text(record, "clockcap_scheme") ?? "—");
            Text("CpuRecoveryRequested", MHz(Bridge.Number(record, "requested_mhz")));
            Text("CpuRecoveryReason", reason);
            Ui<TextBlock>("CpuRecoveryTitle").Foreground =
                (System.Windows.Media.Brush)window.FindResource(CpuReadyToRestore ? "Ink" : "Alert");
            Ui<Border>("CpuRecoveryPanel").Background =
                (System.Windows.Media.Brush)window.FindResource(CpuReadyToRestore ? "Surface" : "AlertSurface");
            Ui<Button>("CpuRestore").Content = state == "original_already_inactive" ? "完成恢复" : "恢复电源方案";
        }

        private void RenderRecovery()
        {
            var record = Pending;
            Visible("RecoveryPanel", record != null);
            if (record == null) return;
            string state = RecoveryState;
            string title, reason;
            switch (state)
            {
                case "ready_to_restore": title = "可以恢复原偏移"; reason = "当前读回值与上次应用值一致。"; break;
                case "original_already_present": title = "原偏移已在设备上"; reason = "可以完成恢复并清理记录。"; break;
                case "driver_changed": title = "驱动版本已变化，暂停恢复";
                    reason = "记录版本 " + Bridge.Text(record, "driver") + " · 当前版本 " + (Bridge.Text(Bridge.Object(current.Gpu, "observation"), "driver") ?? "未知"); break;
                case "offset_changed": title = "偏移已变化，暂停恢复"; reason = "当前设置与保存的原值和上次应用值均不同。"; break;
                case "readback_unavailable": title = "暂无法确认当前偏移";
                    reason = Bridge.Text(current.Gpu, "observation_error") ?? Bridge.Text(Bridge.Object(current.Gpu, "observation"), "offset_error") ?? "请重新检测。"; break;
                case "original_outside_range": title = "原偏移超出当前范围"; reason = "当前驱动无法按记录恢复原值。"; break;
                default: title = "当前设备暂无法恢复"; reason = "该设备和驱动组合没有通过恢复验证。"; break;
            }
            if (!Bridge.IsRecord(RecordId)) reason += " 旧版记录需通过 ClockCap CLI 处理。";
            Text("RecoveryTitle", title);
            Text("RecoveryDevice", (Selection == null ? "GPU" : Selection.Name) + " · " + Bridge.Text(record, "uuid"));
            Text("RecoveryOriginal", MHz(Bridge.Number(record, "original_mhz")));
            Text("RecoveryRequested", MHz(Bridge.Number(record, "requested_mhz")));
            Text("RecoveryCurrent", OffsetText(current.Gpu));
            Text("RecoveryReason", reason);
            Ui<TextBlock>("RecoveryTitle").Foreground = (System.Windows.Media.Brush)window.FindResource(ReadyToRestore ? "Ink" : "Alert");
            Ui<Border>("RecoveryPanel").Background = (System.Windows.Media.Brush)window.FindResource(ReadyToRestore ? "Surface" : "AlertSurface");
            var values = Offsets(current.Gpu);
            Visible("RecoveryDetails", values.Length > 0 && values.Any(value => !Object.Equals(value, values[0])));
            Text("RecoveryPstates", String.Join("  ·  ", values.Select((value, i) => "P" + i + " " + MHz(value as int?))));
            Ui<Button>("GpuRestore").Content = state == "original_already_present" ? "完成恢复" : "恢复原偏移";
            Visible("GpuRestore", ReadyToRestore);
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

        private bool GpuRequest(out int offset)
        {
            Data range = Bridge.Object(Bridge.Object(current.Gpu, "observation"), "offsets");
            return ReadNumber("GpuTarget", out offset) && offset < 0
                && offset >= (Bridge.Number(range, "minimum_mhz") ?? 0)
                && offset <= (Bridge.Number(range, "maximum_mhz") ?? 0);
        }

        private void Controls()
        {
            if (closing) return;
            bool percent = Ui<ComboBox>("CpuMode").SelectedIndex == 1;
            Visible("BaseRow", percent);
            int target; string arguments;
            bool cpuInput = CpuRequest(out target, out arguments);
            Text("CpuPreview", !administrator ? "CPU 写入需以管理员身份启动 ClockCap" :
                cpuInput ? "将请求 " + MHz(target) + " 上限" :
                (percent ? "输入 1–100 和参考 MHz" : "输入 100–64000 MHz"));
            var choice = Selection;
            bool sameGpu = choice != null && choice.Uuid == current.GpuUuid;
            bool verified = Bridge.Flag(Bridge.Object(current.Gpu, "observation"), "offset_write_verified");
            object[] offsets = Offsets(current.Gpu);
            bool uniform = offsets.Length == 16 && offsets.All(value => Object.Equals(value, offsets[0]));
            bool gpuInput = GpuRequest(out target);
            Text("GpuPreview", !verified ? "当前设备或驱动的写入能力尚未验证" :
                !administrator ? "GPU 写入需以管理员身份启动 ClockCap" :
                !uniform ? "当前 P-state 偏移不一致或不可读取" :
                !gpuInput ? "输入驱动范围内的负整数" : "实际核心频率随负载变化");
            Enabled("RefreshButton", !busy);
            Enabled("GpuPicker", !busy);
            Enabled("GpuLookup", !busy && Bridge.IsUuid(Ui<TextBox>("GpuUuid").Text.Trim()));
            Enabled("CpuApply", !busy && administrator && current.Cpu != null && current.CpuError == null && !CpuPending && cpuInput);
            Enabled("CpuRestore", !busy && CpuPending && CpuReadyToRestore
                && Bridge.IsRecord(Bridge.Text(CpuRecord, "clockcap_scheme")));
            Enabled("CpuRecoveryRetry", !busy);
            Enabled("GpuApply", !busy && administrator && sameGpu && verified && uniform && gpuInput && Pending == null);
            Enabled("GpuRestore", !busy && sameGpu && ReadyToRestore && Bridge.IsRecord(RecordId)
                && (administrator || RecoveryState == "original_already_present"));
            Enabled("GpuDismiss", !busy && sameGpu && Pending != null && Bridge.IsRecord(RecordId));
            Enabled("RecoveryRetry", !busy);
        }

        private async Task ApplyCpu()
        {
            int target; string arguments;
            if (!CpuRequest(out target, out arguments)) return;
            await Execute(arguments, null, report => {
                var recovery = Bridge.Object(report.Cpu, "recovery");
                var limits = Bridge.Array(report.Cpu, "frequency_classes").OfType<Data>().ToArray();
                return Bridge.Flag(recovery, "clockcap_scheme_active") && Bridge.Number(recovery, "requested_mhz") == target
                    && limits.Length > 0 && limits.All(row => Bridge.Number(row, "ac_mhz") == target && Bridge.Number(row, "dc_mhz") == target);
            }, "已确认 CPU 配置上限 " + MHz(target) + "。");
        }

        private async Task RestoreCpu()
        {
            var record = Bridge.Object(current.Cpu, "recovery");
            string temporary = Bridge.Text(record, "clockcap_scheme");
            string original = Bridge.Text(record, "original_scheme");
            if (!Bridge.IsRecord(temporary) || !Bridge.IsRecord(original)) return;
            await Execute("cpu restore --if-scheme " + temporary, null, report => {
                if (Bridge.Object(report.Cpu, "recovery") != null) return null;
                string active = Bridge.Text(report.Cpu, "active_scheme");
                if (String.Equals(active, original, StringComparison.OrdinalIgnoreCase))
                    return "原 CPU 电源方案已启用。";
                if (Bridge.IsRecord(active) && !String.Equals(active, temporary, StringComparison.OrdinalIgnoreCase))
                    return "已保留当前电源方案并清理 ClockCap 记录。";
                return null;
            });
        }

        private async Task ApplyGpu()
        {
            GpuChoice choice = Selection; int target;
            if (choice == null || !GpuRequest(out target)) return;
            await Execute("gpu offset apply " + choice.Uuid + " " + Bridge.Number(target), choice.Uuid,
                report => Uniform(report.Gpu, target), "已确认 GPU 图形时钟偏移 " + MHz(target) + "。");
        }

        private async Task RestoreGpu()
        {
            GpuChoice choice = Selection; string record = RecordId; int? original = Bridge.Number(Pending, "original_mhz");
            if (choice == null || !Bridge.IsRecord(record) || !original.HasValue || !ReadyToRestore) return;
            await Execute("gpu offset restore " + choice.Uuid + " --if-record " + record, choice.Uuid,
                report => Uniform(report.Gpu, original.Value) && Bridge.Object(report.Gpu, "recovery") == null,
                "已恢复 GPU 原偏移 " + MHz(original) + "。");
        }

        private async Task DismissGpu()
        {
            GpuChoice choice = Selection; Data recovery = Pending; string record = RecordId;
            if (busy || closing || choice == null || recovery == null || !Bridge.IsRecord(record)) return;
            string details = choice.Label + "\n原值 " + MHz(Bridge.Number(recovery, "original_mhz"))
                + "\n上次应用 " + MHz(Bridge.Number(recovery, "requested_mhz")) + "\n当前 " + OffsetText(current.Gpu)
                + "\n\n结束后会清除这张显卡的恢复记录，保留显卡当前设置。";
            MessageBoxResult decision;
            busy = true;
            try
            {
                decision = MessageBox.Show(window, details, "结束 GPU 恢复", MessageBoxButton.YesNo,
                    MessageBoxImage.Warning, MessageBoxResult.No);
            }
            finally { busy = false; }
            if (decision != MessageBoxResult.Yes) return;
            await Execute("gpu offset dismiss " + choice.Uuid + " --confirm --if-record " + record, choice.Uuid,
                report => report.Gpu != null && Bridge.Object(report.Gpu, "recovery") == null, "已结束恢复，保留当前偏移。");
        }

        private Task Execute(string arguments, string uuid, Func<Snapshot, bool> verified, string success)
        {
            return Execute(arguments, uuid, report => verified(report) ? success : null);
        }

        private async Task Execute(string arguments, string uuid, Func<Snapshot, string> confirmation)
        {
            if (busy || closing) return;
            var selected = Selection;
            string targetGpu = uuid ?? (selected == null ? null : selected.Uuid);
            busy = true;
            Text("StatusLine", "正在执行操作并重新读取状态…");
            Controls();
            try
            {
                string error = await Task.Run(() => {
                    try { Bridge.Run(arguments, false); return null; }
                    catch (Exception failure) { return failure.Message; }
                });
                if (closing) return;
                current = await Task.Run(() => Snapshot.Query(targetGpu));
                notice = error != null ? "操作未完成 · " + error :
                    (confirmation(current) ?? "命令已完成，当前读回尚无法确认预期结果。");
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
