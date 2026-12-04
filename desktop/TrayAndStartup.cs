using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Reflection;
using System.Threading;
using System.Web.Script.Serialization;
using Microsoft.Win32;
using Forms = System.Windows.Forms;

namespace ClockCapDesktop
{
    using Data = Dictionary<string, object>;

    internal sealed class DesktopSettings
    {
        private static readonly string FilePath = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "ClockCap", "desktop-settings.json");

        internal bool HideToTray = true;

        internal static DesktopSettings Load()
        {
            var settings = new DesktopSettings();
            try
            {
                if (!File.Exists(FilePath)) return settings;
                string json = File.ReadAllText(FilePath);
                var data = new JavaScriptSerializer().Deserialize<Data>(json);
                if (data != null && data.ContainsKey("hide_to_tray"))
                {
                    settings.HideToTray = Bridge.Flag(data, "hide_to_tray");
                }
            }
            catch { }
            return settings;
        }

        internal void Save()
        {
            try
            {
                Directory.CreateDirectory(Path.GetDirectoryName(FilePath));
                var payload = new Data();
                payload["hide_to_tray"] = HideToTray;
                string json = new JavaScriptSerializer().Serialize(payload);
                File.WriteAllText(FilePath, json);
            }
            catch (Exception error)
            {
                CrashLog.Write("settings save failed " + error.Message);
            }
        }
    }

    internal static class StartupManager
    {
        private const string TaskName = "ClockCap";
        private const string LegacyRunKeyPath = @"Software\Microsoft\Windows\CurrentVersion\Run";
        private const string LegacyValueName = "ClockCap";

        internal static bool IsEnabled()
        {
            return RunSchtasks("/Query /TN \"" + TaskName + "\"") == 0;
        }

        internal static bool SetEnabled(bool enabled, out string error)
        {
            error = null;
            try
            {
                if (!enabled)
                {
                    RemoveLegacyRunKey();
                    int deleteCode = RunSchtasks("/Delete /TN \"" + TaskName + "\" /F");
                    if (deleteCode != 0 && IsEnabled())
                    {
                        error = "关闭开机自启失败，请确认以管理员身份运行。";
                        return false;
                    }
                    return true;
                }

                string exe = Assembly.GetExecutingAssembly().Location;
                if (String.IsNullOrWhiteSpace(exe))
                {
                    error = "无法定位当前程序路径。";
                    return false;
                }

                string escapedExe = EscapeXml(exe);
                string xml =
                    "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n" +
                    "<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n" +
                    "  <Triggers><LogonTrigger><Enabled>true</Enabled></LogonTrigger></Triggers>\r\n" +
                    "  <Principals><Principal id=\"Author\"><LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>\r\n" +
                    "  <Settings>\r\n" +
                    "    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n" +
                    "    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n" +
                    "    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n" +
                    "    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n" +
                    "    <Enabled>true</Enabled>\r\n" +
                    "  </Settings>\r\n" +
                    "  <Actions Context=\"Author\"><Exec><Command>" + escapedExe + "</Command><Arguments>--autostart</Arguments></Exec></Actions>\r\n" +
                    "</Task>";

                string appDataDir = Path.Combine(
                    Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                    "ClockCap");
                Directory.CreateDirectory(appDataDir);
                string tempXml = Path.Combine(appDataDir, "task-" + Guid.NewGuid().ToString("N") + ".xml");
                try
                {
                    File.WriteAllText(tempXml, xml, System.Text.Encoding.Unicode);
                    int code = RunSchtasks("/Create /TN \"" + TaskName + "\" /XML \"" + tempXml + "\" /F");
                    if (code != 0)
                    {
                        error = "创建开机自启任务失败，请确认以管理员身份运行。";
                        return false;
                    }
                    RemoveLegacyRunKey();
                    return true;
                }
                finally
                {
                    try { if (File.Exists(tempXml)) File.Delete(tempXml); }
                    catch { }
                }
            }
            catch (Exception failure)
            {
                error = "设置开机自启失败：" + failure.Message;
                return false;
            }
        }

        internal static void SyncPathIfEnabled()
        {
            bool hadLegacy = HasLegacyRunKey();
            if (!hadLegacy && !IsEnabled()) return;
            string ignored;
            SetEnabled(true, out ignored);
        }

        private static bool HasLegacyRunKey()
        {
            try
            {
                using (RegistryKey key = Registry.CurrentUser.OpenSubKey(LegacyRunKeyPath, false))
                {
                    if (key == null) return false;
                    object value = key.GetValue(LegacyValueName);
                    return value is string && !String.IsNullOrWhiteSpace((string)value);
                }
            }
            catch { return false; }
        }

        private static void RemoveLegacyRunKey()
        {
            try
            {
                using (RegistryKey key = Registry.CurrentUser.OpenSubKey(LegacyRunKeyPath, true))
                {
                    if (key != null) key.DeleteValue(LegacyValueName, false);
                }
            }
            catch { }
        }

        private static int RunSchtasks(string arguments)
        {
            try
            {
                string schtasks = Path.Combine(
                    Environment.GetFolderPath(Environment.SpecialFolder.System),
                    "schtasks.exe");
                var start = new ProcessStartInfo(schtasks, arguments)
                {
                    UseShellExecute = false,
                    CreateNoWindow = true
                };
                using (var process = Process.Start(start))
                {
                    if (process == null) return -1;
                    if (!process.WaitForExit(10000))
                    {
                        try { if (!process.HasExited) process.Kill(); }
                        catch { }
                        return -1;
                    }
                    return process.ExitCode;
                }
            }
            catch
            {
                return -1;
            }
        }

        private static string EscapeXml(string text)
        {
            return text
                .Replace("&", "&amp;")
                .Replace("<", "&lt;")
                .Replace(">", "&gt;")
                .Replace("\"", "&quot;")
                .Replace("'", "&apos;");
        }
    }

    internal sealed class SingleInstance : IDisposable
    {
        private const string MutexName = @"Local\ClockCap.Desktop.SingleInstance";
        private const string EventName = @"Local\ClockCap.Desktop.Activate";

        private Mutex mutex;
        private bool ownsMutex;
        private EventWaitHandle activateEvent;
        private EventWaitHandle stopEvent;
        private Thread listener;
        private bool disposed;

        internal bool TryAcquire(Action onActivate)
        {
            bool createdNew;
            mutex = new Mutex(true, MutexName, out createdNew);
            ownsMutex = createdNew;
            if (!createdNew)
            {
                try
                {
                    using (var existing = EventWaitHandle.OpenExisting(EventName))
                        existing.Set();
                }
                catch { }
                return false;
            }

            disposed = false;
            activateEvent = new EventWaitHandle(false, EventResetMode.AutoReset, EventName);
            stopEvent = new ManualResetEvent(false);
            listener = new Thread(() =>
            {
                WaitHandle[] handles = new WaitHandle[] { stopEvent, activateEvent };
                while (true)
                {
                    int index;
                    try
                    {
                        index = WaitHandle.WaitAny(handles);
                    }
                    catch (ObjectDisposedException)
                    {
                        break;
                    }
                    if (index == 0) break;
                    if (onActivate != null)
                    {
                        try { onActivate(); }
                        catch { }
                    }
                }
            });
            listener.IsBackground = true;
            listener.Start();
            return true;
        }

        public void Dispose()
        {
            if (disposed) return;
            disposed = true;
            try { if (stopEvent != null) stopEvent.Set(); }
            catch { }
            try
            {
                if (listener != null && listener.IsAlive)
                    listener.Join(2000);
            }
            catch { }
            listener = null;
            try { if (activateEvent != null) activateEvent.Dispose(); }
            catch { }
            activateEvent = null;
            try { if (stopEvent != null) stopEvent.Dispose(); }
            catch { }
            stopEvent = null;
            try
            {
                if (mutex != null)
                {
                    if (ownsMutex)
                    {
                        try { mutex.ReleaseMutex(); }
                        catch { }
                        ownsMutex = false;
                    }
                    mutex.Dispose();
                }
            }
            catch { }
            mutex = null;
        }
    }

    internal sealed class TrayHost : IDisposable
    {
        private readonly Forms.NotifyIcon notifyIcon;
        private readonly Icon ownedIcon;

        internal TrayHost(Action onShow, Action onExit)
        {
            ownedIcon = LoadTrayIcon();
            var menu = new Forms.ContextMenuStrip();
            var showItem = new Forms.ToolStripMenuItem("显示 ClockCap");
            showItem.Click += (sender, args) => { if (onShow != null) onShow(); };
            var exitItem = new Forms.ToolStripMenuItem("退出");
            exitItem.Click += (sender, args) => { if (onExit != null) onExit(); };
            menu.Items.Add(showItem);
            menu.Items.Add(new Forms.ToolStripSeparator());
            menu.Items.Add(exitItem);

            notifyIcon = new Forms.NotifyIcon
            {
                Text = "ClockCap",
                Icon = ownedIcon ?? SystemIcons.Application,
                ContextMenuStrip = menu,
                Visible = false
            };
            notifyIcon.MouseUp += (sender, args) =>
            {
                if (args.Button == Forms.MouseButtons.Left && onShow != null)
                    onShow();
            };
            notifyIcon.DoubleClick += (sender, args) =>
            {
                if (onShow != null) onShow();
            };
        }

        internal bool Visible
        {
            get { return notifyIcon.Visible; }
            set { notifyIcon.Visible = value; }
        }

        private static Icon LoadTrayIcon()
        {
            try
            {
                using (Stream stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("ClockCap.ClockCap.ico"))
                {
                    if (stream != null) return new Icon(stream);
                }
            }
            catch { }
            return null;
        }

        public void Dispose()
        {
            try
            {
                notifyIcon.Visible = false;
                if (notifyIcon.ContextMenuStrip != null)
                    notifyIcon.ContextMenuStrip.Dispose();
                notifyIcon.Dispose();
            }
            catch { }
            try
            {
                if (ownedIcon != null) ownedIcon.Dispose();
            }
            catch { }
        }
    }
}
