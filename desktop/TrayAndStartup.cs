using System;
using System.Collections.Generic;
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
        private const string RunKeyPath = @"Software\Microsoft\Windows\CurrentVersion\Run";
        private const string ValueName = "ClockCap";

        internal static bool IsEnabled()
        {
            try
            {
                using (RegistryKey key = Registry.CurrentUser.OpenSubKey(RunKeyPath, false))
                {
                    if (key == null) return false;
                    object value = key.GetValue(ValueName);
                    return value is string && !String.IsNullOrWhiteSpace((string)value);
                }
            }
            catch
            {
                return false;
            }
        }

        internal static bool SetEnabled(bool enabled, out string error)
        {
            error = null;
            try
            {
                using (RegistryKey key = Registry.CurrentUser.OpenSubKey(RunKeyPath, true)
                    ?? Registry.CurrentUser.CreateSubKey(RunKeyPath))
                {
                    if (key == null)
                    {
                        error = "无法打开开机自启注册表项。";
                        return false;
                    }
                    if (enabled)
                    {
                        string exe = Assembly.GetExecutingAssembly().Location;
                        if (String.IsNullOrWhiteSpace(exe))
                        {
                            error = "无法定位当前程序路径。";
                            return false;
                        }
                        key.SetValue(ValueName, "\"" + exe + "\" --autostart", RegistryValueKind.String);
                    }
                    else
                    {
                        key.DeleteValue(ValueName, false);
                    }
                    return true;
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
            if (!IsEnabled()) return;
            string ignored;
            SetEnabled(true, out ignored);
        }
    }

    internal sealed class SingleInstance : IDisposable
    {
        private const string MutexName = @"Local\ClockCap.Desktop.SingleInstance";
        private const string EventName = @"Local\ClockCap.Desktop.Activate";

        private Mutex mutex;
        private EventWaitHandle activateEvent;
        private EventWaitHandle stopEvent;
        private Thread listener;

        internal bool TryAcquire(Action onActivate)
        {
            bool createdNew;
            mutex = new Mutex(true, MutexName, out createdNew);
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

            activateEvent = new EventWaitHandle(false, EventResetMode.AutoReset, EventName);
            stopEvent = new ManualResetEvent(false);
            listener = new Thread(() =>
            {
                WaitHandle[] handles = new WaitHandle[] { stopEvent, activateEvent };
                while (true)
                {
                    int index = WaitHandle.WaitAny(handles);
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
            try { if (stopEvent != null) stopEvent.Set(); }
            catch { }
            try { if (activateEvent != null) activateEvent.Dispose(); }
            catch { }
            try { if (stopEvent != null) stopEvent.Dispose(); }
            catch { }
            try
            {
                if (mutex != null)
                {
                    mutex.ReleaseMutex();
                    mutex.Dispose();
                }
            }
            catch { }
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
