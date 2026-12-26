using System;
using System.IO;
using System.Net;
using System.Security.Cryptography;
using System.Threading;

namespace NoctlumeSetup
{
    internal static class Release
    {
        internal static readonly Uri Source = new Uri(
            "https://github.com/kyomi-ml/noctlume/releases/download/v" + Pin.Version +
            "/noctlume-" + Pin.Version + "-Portable.exe");

        // GitHub serves release assets through short-lived HTTPS redirects.
        internal static Uri Redirect(Uri source, string location)
        {
            Uri next;
            if (string.IsNullOrWhiteSpace(location) || !Uri.TryCreate(source, location, out next) ||
                next.Scheme != Uri.UriSchemeHttps || !next.IsDefaultPort || next.UserInfo.Length != 0 ||
                (next.Host != "release-assets.githubusercontent.com" && next.Host != "objects.githubusercontent.com"))
                throw new InvalidDataException("GitHub вернул неожиданный адрес загрузки.");
            return next;
        }

        internal static void Copy(Stream input, Stream output, long size, CancellationToken token, IProgress<int> progress)
        {
            byte[] buffer = new byte[128 * 1024];
            long total = 0;
            int last = -1;
            for (;;)
            {
                token.ThrowIfCancellationRequested();
                int count = input.Read(buffer, 0, buffer.Length);
                if (count == 0) break;
                total += count;
                if (total > size) throw new InvalidDataException("Файл больше ожидаемого.");
                output.Write(buffer, 0, count);
                int percent = (int)(100L * total / size);
                if (percent != last && progress != null) progress.Report(percent);
                last = percent;
            }
            if (total != size) throw new InvalidDataException("Загрузка прервалась. Попробуйте ещё раз.");
        }

        internal static void Download(Stream output, CancellationToken token, IProgress<int> progress)
        {
            Uri url = Source;
            for (int attempt = 0; attempt < 4; attempt++)
            {
                token.ThrowIfCancellationRequested();
                var request = (HttpWebRequest)WebRequest.Create(url);
                request.UserAgent = "noctlume-Setup/" + Pin.Version;
                request.AllowAutoRedirect = false;
                request.Timeout = request.ReadWriteTimeout = 30000;
                using (token.Register(request.Abort))
                using (var response = (HttpWebResponse)request.GetResponse())
                {
                    int status = (int)response.StatusCode;
                    if (status == 301 || status == 302 || status == 303 || status == 307 || status == 308)
                    {
                        url = Redirect(url, response.Headers[HttpResponseHeader.Location]);
                        continue;
                    }
                    if (status != 200 || (response.ContentLength >= 0 && response.ContentLength != Pin.Length))
                        throw new InvalidDataException("Ответ GitHub не соответствует этому выпуску.");
                    using (var input = response.GetResponseStream())
                        Copy(input, output, Pin.Length, token, progress);
                    return;
                }
            }
            throw new InvalidDataException("Слишком много перенаправлений от GitHub.");
        }
    }

    internal sealed class Installation
    {
        private const string Owner = "noctlume.setup/1";
        private readonly string marker, stage, previous;
        internal readonly string Folder, App;

        internal Installation(string folder)
        {
            Folder = Path.GetFullPath(folder);
            marker = Path.Combine(Folder, ".noctlume-setup");
            App = Path.Combine(Folder, "noctlume.exe");
            stage = Path.Combine(Folder, "download.part");
            previous = Path.Combine(Folder, "noctlume.previous.exe");
        }

        internal bool Installed { get { return File.Exists(App); } }
        internal bool CanRestore { get { return File.Exists(previous); } }

        private static void CheckPath(string path)
        {
            try
            {
                if ((File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0)
                    throw new IOException("Путь установки содержит ссылку. Проверьте папку программы.");
            }
            catch (FileNotFoundException) { }
            catch (DirectoryNotFoundException) { }
        }

        internal void Validate()
        {
            CheckPath(Path.GetDirectoryName(Folder));
            CheckPath(Folder);
            if (!Directory.Exists(Folder)) return;
            foreach (string file in new[] { marker, App, stage, previous }) CheckPath(file);
            if (File.Exists(marker) && File.ReadAllText(marker) == Owner) return;
            if (Directory.GetFileSystemEntries(Folder).Length != 0)
                throw new IOException("Папка установки уже занята. Переместите свои файлы или используйте Portable.");
        }

        private static string Digest(Stream input)
        {
            using (var sha = SHA256.Create())
                return BitConverter.ToString(sha.ComputeHash(input)).Replace("-", "");
        }

        internal void Install(Action<Stream> receive, long expectedSize, string sha256, CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            Validate();
            Directory.CreateDirectory(Folder);
            if (!File.Exists(marker)) File.WriteAllText(marker, Owner);
            File.Delete(stage); // An interrupted download in our own directory.
            try
            {
                using (var file = new FileStream(stage, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None))
                {
                    receive(file);
                    token.ThrowIfCancellationRequested();
                    file.Flush(true);
                    file.Position = 0;
                    if (file.Length != expectedSize || !String.Equals(Digest(file), sha256, StringComparison.OrdinalIgnoreCase))
                        throw new InvalidDataException("Размер или SHA-256 не совпадает. Установка отменена.");
                }
                token.ThrowIfCancellationRequested();
                if (Installed)
                {
                    using (var existing = File.OpenRead(App))
                        if (String.Equals(Digest(existing), sha256, StringComparison.OrdinalIgnoreCase)) return;
                    token.ThrowIfCancellationRequested();
                    File.Replace(stage, App, previous);
                }
                else File.Move(stage, App);
            }
            finally
            {
                File.Delete(stage);
                if (!Installed && !CanRestore) Remove();
            }
        }

        internal void Restore()
        {
            Validate();
            if (!CanRestore) throw new IOException("Предыдущая версия не найдена.");
            if (Installed) File.Replace(previous, App, null);
            else File.Move(previous, App);
        }

        internal void Remove()
        {
            Validate();
            if (!File.Exists(marker)) return;
            // Keep unrelated files, the user profile and the runtime cache outside this directory.
            foreach (string file in new[] { App, previous, stage, marker }) File.Delete(file);
            if (Directory.GetFileSystemEntries(Folder).Length == 0) Directory.Delete(Folder);
        }
    }
}
