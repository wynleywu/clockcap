using System;
using System.Collections;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Web.Script.Serialization;

namespace ClockCapDesktop
{
    using Data = Dictionary<string, object>;

    internal static class Bridge
    {
        private const string EmbeddedCliResource = "ClockCap.clockcap.exe";
        private static readonly object CliLock = new object();
        private static string cachedCli;
        private const string GuidPattern = @"[a-fA-F0-9]{8}(?:-[a-fA-F0-9]{4}){3}-[a-fA-F0-9]{12}";
        private static readonly Regex Uuid = new Regex(@"\AGPU-" + GuidPattern + @"\z", RegexOptions.CultureInvariant);
        private static readonly Regex AmdId = new Regex(@"\AAMD-[a-fA-F0-9]{8}\z", RegexOptions.CultureInvariant);
        private static readonly Regex Record = new Regex(@"\A" + GuidPattern + @"\z", RegexOptions.CultureInvariant);

        internal static bool IsUuid(string value) { return value != null && Uuid.IsMatch(value); }
        internal static bool IsAmdId(string value) { return value != null && AmdId.IsMatch(value); }
        internal static bool IsGpuId(string value) { return IsUuid(value) || IsAmdId(value); }
        internal static bool IsRecord(string value) { return value != null && Record.IsMatch(value); }
        internal static string Number(int value) { return value.ToString(CultureInfo.InvariantCulture); }

        private const int ReadTimeoutMs = 30000;
        private const int WriteTimeoutMs = 60000;
        private const int KillWaitMs = 5000;

        private static string ResolveCli()
        {
            lock (CliLock)
            {
                if (!String.IsNullOrEmpty(cachedCli) && File.Exists(cachedCli))
                    return cachedCli;

                byte[] embedded = ReadEmbeddedCli();
                if (embedded != null && embedded.Length > 0)
                {
                    cachedCli = EnsureExtractedCli(embedded);
                    return cachedCli;
                }

                string local = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "clockcap.exe");
                cachedCli = local;
                return cachedCli;
            }
        }

        private static byte[] ReadEmbeddedCli()
        {
            using (Stream stream = Assembly.GetExecutingAssembly().GetManifestResourceStream(EmbeddedCliResource))
            {
                if (stream == null) return null;
                using (var buffer = new MemoryStream())
                {
                    stream.CopyTo(buffer);
                    return buffer.ToArray();
                }
            }
        }

        private static string EnsureExtractedCli(byte[] bytes)
        {
            string fullHash = FullSha256(bytes);
            string hash = fullHash.Substring(0, 16);
            string root = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                "ClockCap", "bin");
            string dir = Path.Combine(root, hash);
            string target = Path.Combine(dir, "clockcap.exe");

            if (!MatchesFileSha256(target, bytes.Length, fullHash))
            {
                Directory.CreateDirectory(dir);
                string temp = Path.Combine(dir, "clockcap." + Process.GetCurrentProcess().Id + "." + Guid.NewGuid().ToString("N") + ".tmp");
                try
                {
                    File.WriteAllBytes(temp, bytes);
                    try
                    {
                        File.Move(temp, target);
                    }
                    catch (IOException)
                    {
                        if (!MatchesFileSha256(target, bytes.Length, fullHash))
                        {
                            File.Copy(temp, target, true);
                        }
                    }
                }
                finally
                {
                    try { if (File.Exists(temp)) File.Delete(temp); }
                    catch { }
                }
            }

            CleanupOldCliVersions(root, hash);
            return target;
        }

        private static bool MatchesFileSha256(string path, long expectedLength, string expectedSha256)
        {
            try
            {
                if (!File.Exists(path)) return false;
                if (new FileInfo(path).Length != expectedLength) return false;
                using (var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read))
                using (var sha = SHA256.Create())
                {
                    byte[] digest = sha.ComputeHash(stream);
                    var sb = new StringBuilder(64);
                    for (int i = 0; i < digest.Length; i++)
                        sb.Append(digest[i].ToString("x2", CultureInfo.InvariantCulture));
                    return String.Equals(sb.ToString(), expectedSha256, StringComparison.OrdinalIgnoreCase);
                }
            }
            catch
            {
                return false;
            }
        }

        private static void CleanupOldCliVersions(string root, string currentHash)
        {
            try
            {
                if (!Directory.Exists(root)) return;
                foreach (string directory in Directory.GetDirectories(root))
                {
                    string name = Path.GetFileName(directory);
                    if (String.Equals(name, currentHash, StringComparison.OrdinalIgnoreCase)) continue;
                    try { Directory.Delete(directory, true); }
                    catch { }
                }
            }
            catch { }
        }

        private static string FullSha256(byte[] bytes)
        {
            using (var sha = SHA256.Create())
            {
                byte[] digest = sha.ComputeHash(bytes);
                var sb = new StringBuilder(64);
                for (int i = 0; i < digest.Length; i++)
                    sb.Append(digest[i].ToString("x2", CultureInfo.InvariantCulture));
                return sb.ToString();
            }
        }

        internal static string Run(string arguments, bool readsOnly)
        {
            string cli = ResolveCli();
            var start = new ProcessStartInfo(cli, arguments) {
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
