using System;
using System.Collections;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;
using System.Web.Script.Serialization;

namespace ClockCapDesktop
{
    using Data = Dictionary<string, object>;

    internal static class Bridge
    {
        private static readonly string Cli = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "clockcap.exe");
        private const string GuidPattern = @"[a-fA-F0-9]{8}(?:-[a-fA-F0-9]{4}){3}-[a-fA-F0-9]{12}";
        private static readonly Regex Uuid = new Regex(@"\AGPU-" + GuidPattern + @"\z", RegexOptions.CultureInvariant);
        private static readonly Regex Record = new Regex(@"\A" + GuidPattern + @"\z", RegexOptions.CultureInvariant);

        internal static bool IsUuid(string value) { return value != null && Uuid.IsMatch(value); }
        internal static bool IsRecord(string value) { return value != null && Record.IsMatch(value); }
        internal static string Number(int value) { return value.ToString(CultureInfo.InvariantCulture); }

        private const int ReadTimeoutMs = 30000;
        private const int WriteTimeoutMs = 60000;
        private const int KillWaitMs = 5000;

        internal static string Run(string arguments, bool readsOnly)
        {
            var start = new ProcessStartInfo(Cli, arguments) {
                UseShellExecute = false, CreateNoWindow = true,
                RedirectStandardOutput = true, RedirectStandardError = true,
                StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8,
                WorkingDirectory = AppDomain.CurrentDomain.BaseDirectory
            };
            using (var process = Process.Start(start))
            {
                if (process == null) throw new InvalidOperationException("无法启动 ClockCap 命令行。");
                var output = process.StandardOutput.ReadToEndAsync();
                var errors = process.StandardError.ReadToEndAsync();
                int timeout = readsOnly ? ReadTimeoutMs : WriteTimeoutMs;
                if (!process.WaitForExit(timeout))
                {
                    try { if (!process.HasExited) process.Kill(); }
                    catch (InvalidOperationException) { }
                    catch (Win32Exception) { }
                    process.WaitForExit(KillWaitMs);
                    throw new InvalidOperationException(readsOnly ? "读取硬件状态超时。" : "ClockCap 命令执行超时。");
                }
                string text = output.GetAwaiter().GetResult().Trim();
                string error = errors.GetAwaiter().GetResult().Trim();
                if (process.ExitCode != 0)
                {
                    if (readsOnly && text.StartsWith("{", StringComparison.Ordinal))
                    {
                        Data diagnostic = Parse(text);
                        error = Text(diagnostic, "error") ?? Text(diagnostic, "observation_error")
                            ?? Text(Object(diagnostic, "observation"), "offset_error") ?? error;
                    }
                    throw new InvalidOperationException(String.IsNullOrWhiteSpace(error) ? "ClockCap 命令失败。" : error);
                }
                return text;
            }
        }

        internal static Data Read(string arguments, string kind)
        {
            Data report = Parse(Run(arguments, true));
            if (Number(report, "schema_version") != 1 || Text(report, "kind") != kind || !Flag(report, "ok"))
                throw new InvalidOperationException("桌面界面无法读取当前版本的 ClockCap 状态。");
            return report;
        }

        private static Data Parse(string text) { return new JavaScriptSerializer().Deserialize<Data>(text); }

        internal static object Field(Data source, string key)
        {
            object value;
            return source != null && source.TryGetValue(key, out value) ? value : null;
        }

        internal static Data Object(Data source, string key) { return Field(source, key) as Data; }
        internal static string Text(Data source, string key) { return Field(source, key) as string; }
        internal static bool Flag(Data source, string key) { return System.Object.Equals(Field(source, key), true); }
        internal static int? Number(Data source, string key) { return AsInt(Field(source, key)); }

        internal static int? AsInt(object value)
        {
            if (value == null) return null;
            try
            {
                if (value is int) return (int)value;
                if (value is long)
                {
                    long n = (long)value;
                    if (n < int.MinValue || n > int.MaxValue) return null;
                    return (int)n;
                }
                return Convert.ToInt32(value, CultureInfo.InvariantCulture);
            }
            catch (Exception)
            {
                return null;
            }
        }
        internal static object[] Array(Data source, string key)
        {
            var values = Field(source, key) as IList;
            return values == null ? new object[0] : values.Cast<object>().ToArray();
        }
    }
}
