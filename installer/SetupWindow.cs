using System;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Net;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Forms;
using Microsoft.Win32;

namespace NoctlumeSetup
{
    internal static class WindowsIntegration
    {
        internal static bool HasWebView()
        {
            const string key = @"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
            foreach (RegistryHive hive in new[] { RegistryHive.CurrentUser, RegistryHive.LocalMachine })
            foreach (RegistryView view in new[] { RegistryView.Registry32, RegistryView.Registry64 })
            {
                try
                {
                    using (var root = RegistryKey.OpenBaseKey(hive, view))
                    using (var product = root.OpenSubKey(key))
                    {
                        Version version;
                        if (product != null && Version.TryParse(product.GetValue("pv") as string, out version)
                            && version.Major > 0) return true;
                    }
                }
                catch (UnauthorizedAccessException) { }
                catch (System.Security.SecurityException) { }
                catch (IOException) { }
            }
            return false;
        }

        // Do not change another application's link even if it happens to have the same title.
        internal static bool Shortcut(string programs, string app, bool remove)
        {
            if (String.IsNullOrEmpty(programs) || !Directory.Exists(programs)) return false;
            string path = Path.Combine(programs, "noctlume.lnk");
            bool exists = File.Exists(path);
            if (!exists && remove) return true;
            if (exists && (File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0) return false;
            dynamic shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell", true));
            dynamic link = shell.CreateShortcut(path);
            if (exists && !String.Equals((string)link.TargetPath, app, StringComparison.OrdinalIgnoreCase)) return false;
            if (remove) File.Delete(path);
            else if (!exists)
            {
                link.TargetPath = app;
                link.WorkingDirectory = Path.GetDirectoryName(app);
                link.Description = "noctlume";
                link.Save();
            }
            return true;
        }
    }

    internal sealed class SetupWindow : Form
    {
        private readonly Installation store;
        private readonly Button install = ActionButton("Скачать и установить");
        private readonly Button restore = ActionButton("Вернуть версию");
        private readonly Button remove = ActionButton("Удалить");
        private readonly Button close = ActionButton("Закрыть");
        private readonly Label state = TextLine("");
        private readonly Label current = TextLine("");
        private readonly LinkLabel runtime = new LinkLabel();
        private readonly ProgressBar bar = new ProgressBar();
        private CancellationTokenSource pending;
        private bool closing;

        private static Label TextLine(string text)
        {
            return new Label { Text = text, AutoSize = true, MaximumSize = new Size(596, 0),
                Margin = new Padding(0, 5, 0, 5), UseMnemonic = false };
        }

        private static Button ActionButton(string caption)
        {
            var button = new Button { Text = caption, AutoSize = true, FlatStyle = FlatStyle.Flat,
                Padding = new Padding(9, 5, 9, 5), Margin = new Padding(0, 3, 8, 3) };
            button.FlatAppearance.BorderColor = Color.FromArgb(95, 98, 102);
            return button;
        }

        internal SetupWindow(Installation target)
        {
            store = target;
            Text = "Установка noctlume";
            Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
            Font = new Font("Segoe UI", 10);
            ForeColor = Color.WhiteSmoke;
            BackColor = Color.FromArgb(22, 23, 25);
            AutoScaleMode = AutoScaleMode.Dpi;
            StartPosition = FormStartPosition.CenterScreen;
            FormBorderStyle = FormBorderStyle.FixedDialog;
            MaximizeBox = false;
            AutoSize = true;
            AutoSizeMode = AutoSizeMode.GrowAndShrink;
            var panel = new FlowLayoutPanel { FlowDirection = FlowDirection.TopDown, WrapContents = false,
                AutoSize = true, AutoSizeMode = AutoSizeMode.GrowAndShrink, Padding = new Padding(24, 18, 24, 18) };
            Controls.Add(panel);
            var heading = TextLine("noctlume   " + Pin.Version);
            heading.Font = new Font(Font.FontFamily, 21, FontStyle.Bold);
            var title = new FlowLayoutPanel { AutoSize = true, WrapContents = false, Margin = Padding.Empty };
            title.Controls.Add(new PictureBox { Size = new Size(38, 38), Image = Icon.ToBitmap(),
                SizeMode = PictureBoxSizeMode.Zoom, Margin = new Padding(0, 7, 9, 0) });
            title.Controls.Add(heading);
            panel.Controls.Add(title);
            panel.Controls.Add(current);
            panel.Controls.Add(TextLine("Только для вашей учётной записи Windows. Ярлык появится в меню «Пуск»."));
            panel.Controls.Add(new TextBox { ReadOnly = true, Text = store.App, Width = 596,
                BorderStyle = BorderStyle.FixedSingle, BackColor = Color.FromArgb(35, 36, 39), ForeColor = ForeColor });
            var info = new FlowLayoutPanel { AutoSize = true, WrapContents = false, Margin = Padding.Empty };
            info.Controls.Add(TextLine(String.Format("GitHub Releases  ·  kyomi-ml/noctlume  ·  {0:0.0} МБ  ·", Pin.Length / 1000000.0)));
            var license = new LinkLabel { Text = "GPL-3.0-only", LinkColor = Color.LightSkyBlue, AutoSize = true,
                Margin = new Padding(5, 5, 0, 5) };
            license.LinkClicked += delegate {
                using (var stream = typeof(SetupWindow).Assembly.GetManifestResourceStream("noctlume.LICENSE"))
                using (var reader = new StreamReader(stream))
                using (var dialog = new Form { Text = "noctlume · GPL-3.0-only", StartPosition = FormStartPosition.CenterParent,
                    Width = 740, Height = 520, Icon = Icon })
                {
                    dialog.Controls.Add(new TextBox { Dock = DockStyle.Fill, Multiline = true, ReadOnly = true,
                        ScrollBars = ScrollBars.Vertical, Font = new Font("Consolas", 10),
                        Text = reader.ReadToEnd().Replace("\r\n", "\n").Replace("\n", Environment.NewLine) });
                    dialog.ShowDialog(this);
                }
            };
            info.Controls.Add(license);
            panel.Controls.Add(info);
            var sum = TextLine("SHA-256  " + Pin.Sha256);
            sum.Font = new Font("Consolas", 9);
            sum.ForeColor = Color.Silver;
            panel.Controls.Add(sum);
            panel.Controls.Add(TextLine("Программа не запустится автоматически. Сохраните Setup для отката или удаления." +
                " Профиль, музыка и кэш останутся на компьютере."));
            runtime.Text = "Открыть страницу WebView2 на сайте Microsoft";
            runtime.LinkColor = Color.LightSkyBlue;
            runtime.AutoSize = true;
            runtime.Margin = new Padding(0, 4, 0, 4);
            runtime.LinkClicked += delegate {
                const string url = "https://developer.microsoft.com/microsoft-edge/webview2/";
                try { Process.Start(new ProcessStartInfo(url) { UseShellExecute = true }); }
                catch { MessageBox.Show(this, url, "Microsoft WebView2"); }
            };
            panel.Controls.Add(runtime);
            state.ForeColor = Color.PaleTurquoise;
            state.MinimumSize = new Size(596, 47);
            panel.Controls.Add(state);
            bar.Width = 596;
            bar.Height = 6;
            panel.Controls.Add(bar);
            var actions = new FlowLayoutPanel { AutoSize = true, WrapContents = false, Margin = new Padding(0, 12, 0, 0) };
            install.BackColor = Color.WhiteSmoke;
            install.ForeColor = Color.Black;
            install.FlatAppearance.MouseOverBackColor = Color.Gainsboro;
            actions.Controls.AddRange(new Control[] { install, restore, remove, close });
            panel.Controls.Add(actions);
            install.Click += async delegate { await Install(); };
            remove.Click += delegate { Manage(false); };
            restore.Click += delegate { Manage(true); };
            close.Click += delegate { if (pending == null) Close(); else pending.Cancel(); };
            CancelButton = close;
            FormClosing += delegate(object sender, FormClosingEventArgs e) {
                if (pending != null) { closing = true; pending.Cancel(); e.Cancel = true; }
            };
            RefreshState(null);
        }

        private void RefreshState(string message)
        {
            store.Validate();
            bool present = store.Installed;
            bool available = WindowsIntegration.HasWebView();
            current.Text = present ? "Установлен noctlume" + InstalledVersion() + ". Перед заменой закройте плеер, в том числе в трее."
                                   : "Музыкальный плеер для Windows x64";
            install.Text = !available ? "Проверить WebView2" : present ? "Скачать и заменить" : "Скачать и установить";
            runtime.Visible = !available;
            restore.Visible = store.CanRestore;
            remove.Visible = present || store.CanRestore;
            install.Enabled = restore.Enabled = remove.Enabled = true;
            close.Text = "Закрыть";
            state.Text = message ?? (available ? "Готово к установке. Скачивание начнётся после подтверждения."
                : "Не удалось найти WebView2. Установите Evergreen Runtime и повторите проверку или выберите выпуск Offline.");
        }

        private string InstalledVersion()
        {
            try
            {
                Version version;
                if (Version.TryParse(FileVersionInfo.GetVersionInfo(store.App).ProductVersion, out version)
                    && version.Build >= 0) return " " + version.ToString(3);
            }
            catch (IOException) { }
            catch (System.ComponentModel.Win32Exception) { }
            return "";
        }

        private bool Confirm(string message)
        {
            return MessageBox.Show(this, message, Text, MessageBoxButtons.YesNo,
                MessageBoxIcon.Question, MessageBoxDefaultButton.Button2) == DialogResult.Yes;
        }

        private string UpdateLink(bool deleting)
        {
            try
            {
                if (WindowsIntegration.Shortcut(Environment.GetFolderPath(Environment.SpecialFolder.Programs),
                    store.App, deleting)) return "";
            }
            catch (Exception) { } // The player is usable even when Windows Script Host is disabled.
            return deleting ? " Проверьте ярлык в меню «Пуск»." : " Ярлык создать не удалось. Путь к файлу указан выше.";
        }

        private async Task Install()
        {
            if (!WindowsIntegration.HasWebView() || runtime.Visible) { RefreshState(null); return; }
            if (!Confirm("Скачать noctlume " + Pin.Version + " с GitHub и установить для текущего пользователя?" +
                (store.Installed ? "\nПри замене будет сохранена одна резервная копия текущей версии." : ""))) return;
            install.Enabled = restore.Enabled = remove.Enabled = false;
            close.Text = "Отменить";
            bar.Value = 0;
            state.Text = "Подключение к GitHub…";
            pending = new CancellationTokenSource(TimeSpan.FromMinutes(15));
            CancellationToken token = pending.Token;
            var progress = new Progress<int>(value => {
                if (pending == null) return;
                bar.Value = value;
                state.Text = value == 100 ? "Проверка SHA-256…" : "Скачивание с GitHub · " + value + "%";
            });
            string result;
            try
            {
                await Task.Run(() => store.Install(file => Release.Download(file, token, progress),
                    Pin.Length, Pin.Sha256, token));
                string link = UpdateLink(false);
                result = "noctlume " + Pin.Version + " установлен." +
                    (link.Length == 0 ? " Откройте плеер из меню «Пуск»." : link);
            }
            catch (Exception error)
            {
                result = token.IsCancellationRequested ? "Скачивание отменено или истекло время ожидания." : Explain(error);
                bar.Value = 0;
            }
            finally
            {
                pending.Dispose();
                pending = null;
            }
            if (closing) Close();
            else RefreshState(result);
        }

        private void Manage(bool rollback)
        {
            if (!Confirm(rollback ? "Вернуть предыдущую версию? Текущий EXE будет заменён."
                : "Удалить плеер, его предыдущую копию и ярлык? Профиль, музыка и кэш сохранятся.")) return;
            string result;
            try
            {
                if (rollback) store.Restore();
                else store.Remove();
                result = (rollback ? "Предыдущая версия восстановлена." : "Программа удалена.") + UpdateLink(!rollback);
                bar.Value = 0;
            }
            catch (Exception error) { result = Explain(error); }
            RefreshState(result);
        }

        private static string Explain(Exception error)
        {
            if (error is InvalidDataException) return error.Message;
            if (error is WebException) return "Не удалось получить выпуск с GitHub. Проверьте подключение и доступность версии.";
            return "Проверьте свободное место и доступ к папке. Закройте плеер и повторите попытку.";
        }

        [STAThread]
        public static void Main()
        {
            bool first;
            using (var gate = new Mutex(true, @"Local\noctlume.Setup", out first))
            {
                if (!first) { MessageBox.Show("Установка noctlume уже открыта."); return; }
                Application.EnableVisualStyles();
                Application.SetCompatibleTextRenderingDefault(false);
                ServicePointManager.SecurityProtocol = SecurityProtocolType.Tls12;
                try
                {
                    string local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
                    if (String.IsNullOrEmpty(local)) throw new IOException("Не удалось открыть локальную папку пользователя.");
                    Application.Run(new SetupWindow(new Installation(Path.Combine(local, "Programs", "noctlume"))));
                }
                catch (IOException error) { MessageBox.Show(error.Message, "noctlume"); }
                catch (UnauthorizedAccessException) { MessageBox.Show("Нет доступа к папке установки.", "noctlume"); }
            }
        }
    }
}
