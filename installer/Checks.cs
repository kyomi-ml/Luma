using System;
using System.IO;
using System.Security.Cryptography;
using System.Text;
using System.Threading;

namespace NoctlumeSetup
{
    internal static class Checks
    {
        private static void Expect(bool condition, string message)
        {
            if (!condition) throw new Exception(message);
        }

        private static void Fails<T>(Action action) where T : Exception
        {
            try { action(); }
            catch (T) { return; }
            throw new Exception("Expected " + typeof(T).Name);
        }

        private static string Hash(byte[] bytes)
        {
            using (var sha = SHA256.Create())
                return BitConverter.ToString(sha.ComputeHash(bytes)).Replace("-", "");
        }

        private static void Save(Installation store, byte[] bytes)
        {
            store.Install(output => output.Write(bytes, 0, bytes.Length), bytes.Length, Hash(bytes), CancellationToken.None);
        }

        [STAThread]
        public static void Main(string[] args)
        {
            string root = Path.GetFullPath(args[0]);
            string source = Path.Combine(root, "fixture.bin");
            byte[] original = File.ReadAllBytes(source);
            Expect(Hash(original) == Pin.Sha256 && original.Length == Pin.Length, "build pin");
            Expect(Release.Source.AbsoluteUri == "https://github.com/kyomi-ml/noctlume/releases/download/v" +
                Pin.Version + "/noctlume-" + Pin.Version + "-Portable.exe", "release URL");
            Release.Redirect(Release.Source, "https://release-assets.githubusercontent.com/github-production-release-asset/a");
            foreach (string bad in new[] { "https://github.com/other/project", "http://objects.githubusercontent.com/x",
                "https://objects.githubusercontent.com.evil.example/x", "https://objects.githubusercontent.com:8888/x",
                "https://user@release-assets.githubusercontent.com/x", "file:///C:/test", "" })
                Fails<InvalidDataException>(() => Release.Redirect(Release.Source, bad));
            Fails<InvalidDataException>(() => Release.Copy(new MemoryStream(original), Stream.Null, 1, CancellationToken.None, null));
            Fails<InvalidDataException>(() => Release.Copy(new MemoryStream(original), Stream.Null, 1000, CancellationToken.None, null));
            Console.WriteLine("PASS embedded version, length and SHA-256, GitHub redirect restrictions and size boundaries");

            string folder = Path.Combine(root, "Programs", "noctlume");
            var store = new Installation(folder);
            string profile = Path.Combine(root, "nosociety-music", "profile.txt");
            Directory.CreateDirectory(Path.GetDirectoryName(profile));
            File.WriteAllText(profile, "keep");
            byte[] next = Encoding.ASCII.GetBytes("next version");
            byte[] third = Encoding.ASCII.GetBytes("third version");
            Fails<InvalidDataException>(() => store.Install(file => file.Write(next, 0, next.Length),
                next.Length, Pin.Sha256, CancellationToken.None));
            Expect(!Directory.Exists(folder), "first failure cleanup");
            store.Install(file => Release.Copy(new MemoryStream(original), file, Pin.Length, CancellationToken.None, null),
                Pin.Length, Pin.Sha256, CancellationToken.None);
            Expect(Hash(File.ReadAllBytes(store.App)) == Pin.Sha256 && !store.CanRestore, "first install");
            File.WriteAllText(Path.Combine(folder, "download.part"), "interrupted");
            Save(store, next);
            Expect(store.CanRestore, "preserve previous");
            Save(store, next);
            Fails<InvalidDataException>(() => store.Install(file => file.Write(next, 0, next.Length),
                next.Length, Pin.Sha256, CancellationToken.None));
            Fails<IOException>(() => store.Install(file => { throw new IOException("injected"); },
                Pin.Length, Pin.Sha256, CancellationToken.None));
            using (var cancel = new CancellationTokenSource())
                Fails<OperationCanceledException>(() => store.Install(file => cancel.Cancel(), Pin.Length, Pin.Sha256, cancel.Token));
            Expect(!File.Exists(Path.Combine(folder, "download.part")), "no partial file");
            Expect(Hash(File.ReadAllBytes(store.App)) == Hash(next), "keep working app");
            store.Restore();
            Expect(Hash(File.ReadAllBytes(store.App)) == Pin.Sha256 && !store.CanRestore, "restore original");
            Save(store, next);
            Save(store, third);
            store.Restore();
            Expect(Hash(File.ReadAllBytes(store.App)) == Hash(next), "only previous version restored");
            Console.WriteLine("PASS clean install, interrupted update, cancellation, same-version reinstall, repeated updates and rollback");

            string links = Path.Combine(root, "links");
            Directory.CreateDirectory(links);
            Expect(WindowsIntegration.Shortcut(links, store.App, false), "temporary shortcut");
            Expect(!WindowsIntegration.Shortcut(links, source, true), "retain unrelated shortcut");
            Expect(WindowsIntegration.Shortcut(links, store.App, true), "remove temporary shortcut");
            Save(store, third);
            string extra = Path.Combine(folder, "user.txt");
            File.WriteAllText(extra, "retain");
            store.Remove();
            Expect(!store.Installed && !store.CanRestore && File.ReadAllText(profile) == "keep"
                && File.ReadAllText(extra) == "retain", "preserve user files");
            File.WriteAllText(store.App, "foreign");
            Fails<IOException>(() => Save(store, original));
            Fails<IOException>(() => store.Remove());
            Expect(File.ReadAllText(store.App) == "foreign", "unmanaged folder");
            Console.WriteLine("PASS isolated shortcut, uninstall, profile preservation and foreign-file protection");
        }
    }
}
