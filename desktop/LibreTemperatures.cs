using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Net;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;

namespace ClockCapDesktop
{
    using Data = Dictionary<string, object>;

    internal sealed class LibreTemperatures
    {
        private const int TimeoutMs = 600;
        private const int MaxBytes = 512 * 1024;
        private static readonly string[] CpuTypes = { "/intelcpu/", "/amdcpu/" };
        private static readonly string[] GpuTypes = { "/gpu-nvidia/", "/gpu-amd/", "/gpu-intel/", "/gpu-intel-integrated/" };
        private static readonly string[] CpuNames = { "CPU Package", "Core (Tdie)", "Core (Tctl/Tdie)", "Core (Tctl)", "Core Max" };
        private static readonly string[] CpuLabels = { "封装温度", "CPU Tdie", "CPU Tctl/Tdie", "CPU Tctl", "最高核心温度" };
        private static readonly string[] GpuNames = { "GPU Core", "GPU Hot Spot" };
        private static readonly string[] GpuLabels = { "核心温度", "热点温度" };

        internal string Cpu { get; private set; }
        internal string[] Gpus { get; private set; }

        internal static LibreTemperatures Read()
        {
            try
            {
                var request = (HttpWebRequest)WebRequest.Create("http://127.0.0.1:8085/data.json");
                request.Proxy = null;
                request.AllowAutoRedirect = false;
                request.Timeout = TimeoutMs;
                request.ReadWriteTimeout = TimeoutMs;
                request.KeepAlive = false;
                request.CachePolicy = new System.Net.Cache.RequestCachePolicy(System.Net.Cache.RequestCacheLevel.BypassCache);

                // Cover the entire response, including slow or chunked bodies.
                using (var deadline = new Timer(state => ((HttpWebRequest)state).Abort(), request, TimeoutMs, System.Threading.Timeout.Infinite))
                using (var response = (HttpWebResponse)request.GetResponse())
                {
                    if (response.StatusCode != HttpStatusCode.OK || response.ContentLength > MaxBytes)
                        return null;
                    using (var stream = response.GetResponseStream())
                    using (var body = new MemoryStream())
                    {
                        if (stream == null) return null;
                        var buffer = new byte[8192];
                        int count;
                        while ((count = stream.Read(buffer, 0, Math.Min(buffer.Length, MaxBytes + 1 - (int)body.Length))) > 0)
                        {
                            body.Write(buffer, 0, count);
                            if (body.Length > MaxBytes) return null;
                        }
                        return Parse(new UTF8Encoding(false, true).GetString(body.ToArray()));
                    }
                }
            }
            catch (WebException) { return null; }
            catch (IOException) { return null; }
            catch (ArgumentException) { return null; }
            catch (InvalidOperationException) { return null; }
        }

        internal static LibreTemperatures Parse(string json)
        {
            var serializer = new JavaScriptSerializer { MaxJsonLength = MaxBytes, RecursionLimit = 24 };
            var root = serializer.Deserialize<Data>(json);
            var hardware = Nodes(root).Where(node => !String.IsNullOrEmpty(Bridge.Text(node, "HardwareId")))
                .GroupBy(node => Bridge.Text(node, "HardwareId"), StringComparer.OrdinalIgnoreCase)
                .Where(group => group.Count() == 1).Select(group => group.First()).ToArray();
            var cpus = hardware.Where(node => IsHardware(node, CpuTypes)).ToArray();
            var gpus = hardware.Where(node => IsHardware(node, GpuTypes))
                .OrderBy(node => (Bridge.Text(node, "HardwareId") ?? "").StartsWith("/gpu-nvidia/", StringComparison.OrdinalIgnoreCase))
                .Select(FormatGpu).Where(line => line != null).ToArray();

            for (int i = 0; i < CpuNames.Length; ++i)
            {
                var values = cpus.Select(cpu => Sensor(cpu, CpuNames[i])).Where(value => value.HasValue).ToArray();
                if (values.Length == 0) continue;
                string label = CpuLabels[i];
                if (i == 0 && values.Length > 1) label = "最高封装温度";
                if (values.Length > 1 && i != 0 && i != 4) label += "（最高）";
                return new LibreTemperatures { Cpu = Format(label, values.Max().Value), Gpus = gpus };
            }
            return new LibreTemperatures { Gpus = gpus };
        }

        private static bool IsHardware(Data node, string[] prefixes)
        {
            string id = Bridge.Text(node, "HardwareId") ?? "";
            return prefixes.Any(prefix => id.StartsWith(prefix, StringComparison.OrdinalIgnoreCase)
                && id.Length > prefix.Length);
        }

        private static IEnumerable<Data> Nodes(Data node)
        {
            if (node == null) yield break;
            yield return node;
            foreach (var child in Bridge.Array(node, "Children").OfType<Data>())
                foreach (var descendant in Nodes(child))
                    yield return descendant;
        }

        private static double? Sensor(Data hardware, string name)
        {
            string prefix = Bridge.Text(hardware, "HardwareId") + "/temperature/";
            var matches = Nodes(hardware).Where(node =>
                String.Equals(Bridge.Text(node, "Type"), "Temperature", StringComparison.OrdinalIgnoreCase)
                && String.Equals(Bridge.Text(node, "Text"), name, StringComparison.OrdinalIgnoreCase)
                && (Bridge.Text(node, "SensorId") ?? "").StartsWith(prefix, StringComparison.OrdinalIgnoreCase)).ToArray();
            if (matches.Length != 1) return null;
            var nodeValue = matches[0];
            object raw;
            if (nodeValue.TryGetValue("RawValue", out raw) && (raw is int || raw is long || raw is decimal || raw is double))
                return ValidTemperature(Convert.ToDouble(raw, CultureInfo.InvariantCulture));
            string value = (Bridge.Text(nodeValue, "Value") ?? "").Trim();
            if (value.EndsWith(" °F", StringComparison.OrdinalIgnoreCase))
            {
                double fahrenheit;
                return ParseNumber(value.Substring(0, value.Length - 3), out fahrenheit)
                    ? ValidTemperature((fahrenheit - 32) * 5 / 9) : null;
            }
            double celsius;
            return value.EndsWith(" °C", StringComparison.OrdinalIgnoreCase)
                && ParseNumber(value.Substring(0, value.Length - 3), out celsius) ? ValidTemperature(celsius) : null;
        }

        private static bool ParseNumber(string text, out double value)
        {
            return Double.TryParse(text.Replace(',', '.'), NumberStyles.Float, CultureInfo.InvariantCulture, out value);
        }

        private static double? ValidTemperature(double value)
        {
            return value >= -50 && value <= 150 ? (double?)value : null;
        }

        private static string FormatGpu(Data hardware)
        {
            string name = (Bridge.Text(hardware, "Text") ?? "").Trim().Replace('\r', ' ').Replace('\n', ' ');
            if (name.Length == 0 || name.Length > 128) return null;
            for (int i = 0; i < GpuNames.Length; ++i)
            {
                double? value = Sensor(hardware, GpuNames[i]);
                if (value.HasValue)
                    return name + " · " + Format(GpuLabels[i], value.Value) + " (" + Bridge.Text(hardware, "HardwareId") + ")";
            }
            return null;
        }

        private static string Format(string label, double value)
        {
            return label + " " + value.ToString("0.#", CultureInfo.InvariantCulture) + " °C";
        }
    }
}
