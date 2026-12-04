using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Net;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Web.Script.Serialization;

namespace ClockCapDesktop
{
    using Data = Dictionary<string, object>;

    internal sealed class ReadyUpdate
    {
        internal readonly string Version;
        internal readonly string FilePath;
        internal readonly string ExpectedSha256;
        internal readonly long ExpectedSize;

        internal ReadyUpdate(string version, string filePath, string expectedSha256, long expectedSize)
        {
            Version = version;
            FilePath = filePath;
            ExpectedSha256 = expectedSha256;
            ExpectedSize = expectedSize;
        }
    }

    internal static class Updater
    {
        private const string ReleaseUrl = "https://api.github.com/repos/wynleywu/clockcap/releases/latest";
        private const string AssetName = "ClockCap.exe";
        private const int CheckTimeoutMs = 10000;
        private const int DownloadTimeoutMs = 90000;
        private const int MaxTextBytes = 1024 * 1024;
        private const long MaxBinaryBytes = 64L * 1024 * 1024;

        private static readonly string UpdatesRoot = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
            "ClockCap", "updates");

        internal static string CurrentVersionText
        {
            get
            {
                var info = (AssemblyInformationalVersionAttribute)Attribute.GetCustomAttribute(
                    Assembly.GetExecutingAssembly(), typeof(AssemblyInformationalVersionAttribute));
                if (info != null && !String.IsNullOrWhiteSpace(info.InformationalVersion))
                    return info.InformationalVersion.Trim();
                Version v = Assembly.GetExecutingAssembly().GetName().Version;
                return v == null ? "0.0.0" : v.Major + "." + v.Minor + "." + v.Build;
            }
        }

        internal static ReadyUpdate CheckAndDownload()
        {
            try
            {
                ServicePointManager.SecurityProtocol = SecurityProtocolType.Tls12;
                Version current = ParseVersion(CurrentVersionText);
                CleanupOldUpdates(current);

                string json = DownloadString(ReleaseUrl, CheckTimeoutMs);
                if (String.IsNullOrWhiteSpace(json)) return null;

                var serializer = new JavaScriptSerializer();
                var release = serializer.Deserialize<Data>(json);
                if (release == null) return null;
                if (Bridge.Flag(release, "draft") || Bridge.Flag(release, "prerelease")) return null;

                string tag = Bridge.Text(release, "tag_name");
                Version remote = ParseVersion(tag);
                if (remote == null || current == null || remote <= current) return null;

                string remoteText = FormatVersion(remote);
                string downloadUrl = null;
                long expectedSize = 0;
                string shaUrl = null;

                object[] assets = Bridge.Array(release, "assets");
                foreach (object item in assets)
                {
                    var asset = item as Data;
                    if (asset == null) continue;
                    string name = Bridge.Text(asset, "name");
                    string assetUrl = Bridge.Text(asset, "browser_download_url");
                    if (String.IsNullOrWhiteSpace(name) || !IsTrustedHttpsUrl(assetUrl)) continue;

                    if (String.Equals(name, AssetName, StringComparison.OrdinalIgnoreCase))
                    {
                        downloadUrl = assetUrl;
                        expectedSize = ReadLong(asset, "size");
                    }
                    else if (String.Equals(name, "SHA256SUMS.txt", StringComparison.OrdinalIgnoreCase)
                        || String.Equals(name, AssetName + ".sha256", StringComparison.OrdinalIgnoreCase))
                    {
                        shaUrl = assetUrl;
                    }
                }

                if (String.IsNullOrWhiteSpace(downloadUrl) || String.IsNullOrWhiteSpace(shaUrl))
                {
                    CrashLog.Write("update skipped missing asset or sha256 version=" + remoteText);
                    return null;
                }
                if (expectedSize <= 0 || expectedSize > MaxBinaryBytes) return null;

                string expectedSha = FetchExpectedSha256(shaUrl);
                if (String.IsNullOrEmpty(expectedSha))
                {
                    CrashLog.Write("update skipped sha256 unavailable version=" + remoteText);
                    return null;
                }

                string versionDir = Path.Combine(UpdatesRoot, remoteText);
                string targetPath = Path.Combine(versionDir, AssetName);

                if (ValidateExecutable(targetPath, expectedSize, expectedSha))
                    return new ReadyUpdate(remoteText, targetPath, expectedSha, expectedSize);

                Directory.CreateDirectory(versionDir);
                string partPath = Path.Combine(versionDir, AssetName + "." + Process.GetCurrentProcess().Id + ".part");
                try
                {
                    DownloadFile(downloadUrl, partPath, DownloadTimeoutMs, MaxBinaryBytes);
                    if (!ValidateExecutable(partPath, expectedSize, expectedSha))
                    {
                        CrashLog.Write("update validation failed version=" + remoteText);
                        return null;
                    }
                    if (File.Exists(targetPath)) File.Delete(targetPath);
                    File.Move(partPath, targetPath);
                    CrashLog.Write("update ready version=" + remoteText);
                    return new ReadyUpdate(remoteText, targetPath, expectedSha, expectedSize);
                }
                finally
                {
                    try { if (File.Exists(partPath)) File.Delete(partPath); }
                    catch { }
                }
            }
            catch (Exception error)
            {
                CrashLog.Write("update check skipped " + error.Message);
                return null;
            }
        }

        internal static bool ApplyAndRestart(ReadyUpdate update, out string error)
        {
            error = null;
            if (update == null || String.IsNullOrWhiteSpace(update.FilePath)
                || !ValidateExecutable(update.FilePath, update.ExpectedSize, update.ExpectedSha256))
            {
                error = "更新文件校验失败或已失效，请稍后重试。";
                return false;
            }

            string currentExe = Assembly.GetExecutingAssembly().Location;
            if (String.IsNullOrWhiteSpace(currentExe) || !File.Exists(currentExe))
            {
                error = "无法定位当前程序路径。";
                return false;
            }

            string powerShell = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.System),
                @"WindowsPowerShell\v1.0\powershell.exe");
            if (!File.Exists(powerShell))
            {
                error = "未找到系统 PowerShell，无法执行自动更新。";
                return false;
            }

            try
            {
                Directory.CreateDirectory(UpdatesRoot);
                string scriptPath = Path.Combine(UpdatesRoot, "apply-update-" + Guid.NewGuid().ToString("N") + ".ps1");
                string script =
                    "param([int]$TargetPid, [string]$Source, [string]$Target, [string]$ExpectedSha)\r\n" +
                    "$deadline = (Get-Date).AddSeconds(15)\r\n" +
                    "while ((Get-Date) -lt $deadline) {\r\n" +
                    "    if (-not (Get-Process -Id $TargetPid -ErrorAction SilentlyContinue)) { break }\r\n" +
                    "    Start-Sleep -Milliseconds 150\r\n" +
                    "}\r\n" +
                    "$actual = (Get-FileHash -LiteralPath $Source -Algorithm SHA256 -ErrorAction SilentlyContinue).Hash\r\n" +
                    "if (-not $actual -or $actual.ToLowerInvariant() -ne $ExpectedSha.ToLowerInvariant()) {\r\n" +
                    "    Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue\r\n" +
                    "    exit 1\r\n" +
                    "}\r\n" +
                    "$workDir = Split-Path -Parent $Target\r\n" +
                    "$staged = $Target + '.updating.' + $PID\r\n" +
                    "$copied = $false\r\n" +
                    "for ($i = 0; $i -lt 24; $i++) {\r\n" +
                    "    try {\r\n" +
                    "        Copy-Item -LiteralPath $Source -Destination $staged -Force -ErrorAction Stop\r\n" +
                    "        Move-Item -LiteralPath $staged -Destination $Target -Force -ErrorAction Stop\r\n" +
                    "        $copied = $true\r\n" +
                    "        break\r\n" +
                    "    } catch {\r\n" +
                    "        Remove-Item -LiteralPath $staged -Force -ErrorAction SilentlyContinue\r\n" +
                    "        Start-Sleep -Milliseconds 250\r\n" +
                    "    }\r\n" +
                    "}\r\n" +
                    "if ($copied) {\r\n" +
                    "    Start-Process -FilePath $Target -WorkingDirectory $workDir\r\n" +
                    "}\r\n" +
                    "Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue\r\n";

                File.WriteAllText(scriptPath, script, new UTF8Encoding(true));

                string workDir = Path.GetDirectoryName(currentExe) ?? AppDomain.CurrentDomain.BaseDirectory;
                string arguments = String.Format(
                    CultureInfo.InvariantCulture,
                    "-NoProfile -NonInteractive -WindowStyle Hidden -ExecutionPolicy Bypass -File \"{0}\" -TargetPid {1} -Source \"{2}\" -Target \"{3}\" -ExpectedSha \"{4}\"",
                    scriptPath,
                    Process.GetCurrentProcess().Id,
                    update.FilePath,
                    currentExe,
                    update.ExpectedSha256);

                bool needElevation = !CanWriteDirectory(workDir);
                var start = new ProcessStartInfo(powerShell, arguments)
                {
                    UseShellExecute = needElevation,
                    CreateNoWindow = !needElevation,
                    WindowStyle = ProcessWindowStyle.Hidden
                };
                if (needElevation) start.Verb = "runas";

                Process.Start(start);
                CrashLog.Write("update applying version=" + update.Version);
                return true;
            }
            catch (Win32Exception)
            {
                error = "已取消更新授权。";
                return false;
            }
            catch (Exception failure)
            {
                error = "无法启动更新：" + failure.Message;
                return false;
            }
        }

        private static bool IsTrustedHttpsUrl(string url)
        {
            Uri uri;
            return !String.IsNullOrWhiteSpace(url)
                && Uri.TryCreate(url, UriKind.Absolute, out uri)
                && String.Equals(uri.Scheme, Uri.UriSchemeHttps, StringComparison.OrdinalIgnoreCase);
        }

        private static bool CanWriteDirectory(string directory)
        {
            try
            {
                string probe = Path.Combine(directory, ".clockcap-write-" + Guid.NewGuid().ToString("N") + ".tmp");
                File.WriteAllText(probe, "");
                File.Delete(probe);
                return true;
            }
            catch
            {
                return false;
            }
        }

        private static string DownloadString(string url, int timeoutMs)
        {
            var request = (HttpWebRequest)WebRequest.Create(url);
            request.Method = "GET";
            request.Timeout = timeoutMs;
            request.ReadWriteTimeout = timeoutMs;
            request.UserAgent = "ClockCap/" + CurrentVersionText;
            request.Accept = "application/vnd.github+json";
            using (var response = (HttpWebResponse)request.GetResponse())
            using (Stream stream = response.GetResponseStream())
            {
                if (stream == null) return null;
                using (var buffer = new MemoryStream())
                {
                    CopyBounded(stream, buffer, MaxTextBytes);
                    return Encoding.UTF8.GetString(buffer.ToArray());
                }
            }
        }

        private static void DownloadFile(string url, string destination, int timeoutMs, long maxBytes)
        {
            var request = (HttpWebRequest)WebRequest.Create(url);
            request.Method = "GET";
            request.Timeout = timeoutMs;
            request.ReadWriteTimeout = timeoutMs;
            request.AllowAutoRedirect = true;
            request.UserAgent = "ClockCap/" + CurrentVersionText;
            using (var response = (HttpWebResponse)request.GetResponse())
            using (Stream input = response.GetResponseStream())
            using (var output = new FileStream(destination, FileMode.Create, FileAccess.Write, FileShare.None))
            {
                if (input == null) throw new IOException("空响应流");
                CopyBounded(input, output, maxBytes);
            }
        }

        private static void CopyBounded(Stream input, Stream output, long maxBytes)
        {
            byte[] chunk = new byte[16384];
            long total = 0;
            int read;
            while ((read = input.Read(chunk, 0, chunk.Length)) > 0)
            {
                total += read;
                if (total > maxBytes) throw new IOException("响应大小超出限制");
                output.Write(chunk, 0, read);
            }
        }

        private static string FetchExpectedSha256(string shaUrl)
        {
            if (!IsTrustedHttpsUrl(shaUrl)) return null;
            try
            {
                string content = DownloadString(shaUrl, CheckTimeoutMs);
                if (String.IsNullOrWhiteSpace(content)) return null;
                foreach (string rawLine in content.Split(new[] { '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries))
                {
                    string line = rawLine.Trim();
                    var match = Regex.Match(line, @"\b([a-fA-F0-9]{64})\b");
                    if (!match.Success) continue;
                    if (line.IndexOf(AssetName, StringComparison.OrdinalIgnoreCase) >= 0 || content.IndexOf('\n') < 0)
                        return match.Groups[1].Value.ToLowerInvariant();
                }
            }
            catch { }
            return null;
        }

        private static bool ValidateExecutable(string path, long expectedSize, string expectedSha)
        {
            if (String.IsNullOrEmpty(expectedSha) || !File.Exists(path)) return false;
            var info = new FileInfo(path);
            if (info.Length < 1024 || info.Length > MaxBinaryBytes) return false;
            if (expectedSize > 0 && info.Length != expectedSize) return false;

            using (var stream = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read))
            {
                int b0 = stream.ReadByte();
                int b1 = stream.ReadByte();
                if (b0 != 0x4D || b1 != 0x5A) return false;
                stream.Position = 0;
                using (var sha = SHA256.Create())
                {
                    byte[] digest = sha.ComputeHash(stream);
                    var sb = new StringBuilder(64);
                    for (int i = 0; i < digest.Length; i++)
                        sb.Append(digest[i].ToString("x2", CultureInfo.InvariantCulture));
                    return String.Equals(sb.ToString(), expectedSha, StringComparison.OrdinalIgnoreCase);
                }
            }
        }

        private static void CleanupOldUpdates(Version current)
        {
            try
            {
                if (!Directory.Exists(UpdatesRoot)) return;
                foreach (string dir in Directory.GetDirectories(UpdatesRoot))
                {
                    Version cached = ParseVersion(Path.GetFileName(dir));
                    if (cached != null && current != null && cached <= current)
                    {
                        try { Directory.Delete(dir, true); }
                        catch { }
                    }
                }
                foreach (string script in Directory.GetFiles(UpdatesRoot, "apply-update-*.ps1"))
                {
                    try { File.Delete(script); }
                    catch { }
                }
            }
            catch { }
        }

        private static long ReadLong(Data source, string key)
        {
            object value = Bridge.Field(source, key);
            if (value == null) return 0;
            try { return Convert.ToInt64(value, CultureInfo.InvariantCulture); }
            catch { return 0; }
        }

        private static Version ParseVersion(string text)
        {
            if (String.IsNullOrWhiteSpace(text)) return null;
            string cleaned = text.Trim();
            if (cleaned.StartsWith("v", StringComparison.OrdinalIgnoreCase))
                cleaned = cleaned.Substring(1);
            int dash = cleaned.IndexOf('-');
            if (dash >= 0) cleaned = cleaned.Substring(0, dash);
            Version parsed;
            if (!Version.TryParse(cleaned, out parsed)) return null;
            return new Version(
                parsed.Major,
                parsed.Minor < 0 ? 0 : parsed.Minor,
                parsed.Build < 0 ? 0 : parsed.Build,
                parsed.Revision < 0 ? 0 : parsed.Revision);
        }

        private static string FormatVersion(Version version)
        {
            return version.Revision > 0
                ? String.Format(CultureInfo.InvariantCulture, "{0}.{1}.{2}.{3}", version.Major, version.Minor, version.Build, version.Revision)
                : String.Format(CultureInfo.InvariantCulture, "{0}.{1}.{2}", version.Major, version.Minor, version.Build);
        }
    }
}
