using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Reflection;
using System.Text;
using System.Web.Script.Serialization;
using LibreHardwareMonitor.Hardware;

namespace ClockCapLhm
{
    internal static class LhmProbe
    {
        private sealed class UpdateVisitor : IVisitor
        {
            public void VisitComputer(IComputer computer)
            {
                computer.Traverse(this);
            }

            public void VisitHardware(IHardware hardware)
            {
                hardware.Update();
                foreach (IHardware sub in hardware.SubHardware)
                    sub.Accept(this);
            }

            public void VisitSensor(ISensor sensor)
            {
            }

            public void VisitParameter(IParameter parameter)
            {
            }
        }

        static LhmProbe()
        {
            AppDomain.CurrentDomain.AssemblyResolve += ResolveFromDirectory;
        }

        private static Assembly ResolveFromDirectory(object sender, ResolveEventArgs args)
        {
            string name = new AssemblyName(args.Name).Name;
            if (String.IsNullOrEmpty(name) || name.EndsWith(".resources", StringComparison.OrdinalIgnoreCase))
                return null;
            string path = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, name + ".dll");
            return File.Exists(path) ? Assembly.LoadFrom(path) : null;
        }

        [STAThread]
        private static int Main()
        {
            Computer computer = new Computer();
            computer.IsCpuEnabled = true;
            computer.IsGpuEnabled = true;
            try
            {
                computer.Open();
                computer.Accept(new UpdateVisitor());
                var root = new Dictionary<string, object>();
                var children = new ArrayList();
                foreach (IHardware hardware in computer.Hardware)
                    children.Add(Node(hardware));
                root["Children"] = children;
                var serializer = new JavaScriptSerializer { MaxJsonLength = 512 * 1024 };
                Console.OutputEncoding = new UTF8Encoding(false);
                Console.Write(serializer.Serialize(root));
                return 0;
            }
            catch
            {
                return 1;
            }
            finally
            {
                try { computer.Close(); }
                catch { }
            }
        }

        private static Dictionary<string, object> Node(IHardware hardware)
        {
            var data = new Dictionary<string, object>();
            data["HardwareId"] = hardware.Identifier.ToString();
            data["Text"] = hardware.Name;
            var children = new ArrayList();
            foreach (ISensor sensor in hardware.Sensors)
            {
                if (sensor.SensorType != SensorType.Temperature || !sensor.Value.HasValue)
                    continue;
                var item = new Dictionary<string, object>();
                item["Type"] = "Temperature";
                item["Text"] = sensor.Name;
                item["SensorId"] = sensor.Identifier.ToString();
                item["RawValue"] = (double)sensor.Value.Value;
                children.Add(item);
            }
            foreach (IHardware sub in hardware.SubHardware)
                children.Add(Node(sub));
            data["Children"] = children;
            return data;
        }
    }
}
