using System;

namespace ClockCapDesktop
{
    internal static class LibreTemperaturesCheck
    {
        private static int Main()
        {
            const string json = @"{
""Children"":[
  {""HardwareId"":""/intelcpu/0"",""Text"":""CPU"",""Children"":[
    {""Type"":""Temperature"",""Text"":""CPU Package"",""SensorId"":""/intelcpu/0/temperature/0"",""RawValue"":81}
  ]},
  {""HardwareId"":""/gpu-amd/1"",""Text"":""Radeon"",""Children"":[
    {""Type"":""Temperature"",""Text"":""GPU Core"",""SensorId"":""/gpu-amd/1/temperature/0"",""RawValue"":64}
  ]},
  {""HardwareId"":""/gpu-nvidia/0"",""Text"":""GeForce"",""Children"":[
    {""Type"":""Temperature"",""Text"":""GPU Hot Spot"",""SensorId"":""/gpu-nvidia/0/temperature/1"",""RawValue"":72}
  ]}
]}";
            var parsed = LibreTemperatures.Parse(json);
            if (parsed == null || parsed.Cpu != "封装温度 81 °C")
                throw new InvalidOperationException("CPU parse failed: " + (parsed == null ? "null" : parsed.Cpu));
            if (parsed.Gpus == null || parsed.Gpus.Length != 2)
                throw new InvalidOperationException("GPU count failed");
            if (parsed.Gpus[0].IndexOf("Radeon", StringComparison.Ordinal) < 0
                || parsed.Gpus[0].IndexOf("核心温度 64 °C", StringComparison.Ordinal) < 0)
                throw new InvalidOperationException("AMD GPU parse failed: " + parsed.Gpus[0]);
            if (parsed.Gpus[1].IndexOf("GeForce", StringComparison.Ordinal) < 0
                || parsed.Gpus[1].IndexOf("热点温度 72 °C", StringComparison.Ordinal) < 0)
                throw new InvalidOperationException("NVIDIA GPU parse failed: " + parsed.Gpus[1]);
            Console.WriteLine("libre-parse-ok");
            return 0;
        }
    }
}
