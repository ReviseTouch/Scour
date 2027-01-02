# Scour

<img src="assets/scour.svg" width="72" alt="">

*English: [README.md](README.md)*

Scour, Linux için bir dosya indeksleyici ve arama aracıdır. Yapılandırılmış
birimlerdeki her dosya ve klasörü kendi indeksinde tutar, dosya sistemi
değiştikçe indeksi günceller ve aramaları milisaniyeler içinde bu indeksten
cevaplar. Aynı indeks, bir MCP sunucusu üzerinden dil modellerine de açılır.
Rust ile yazılmıştır; dışarıdan bir arama motoruna ya da veritabanına bağımlı
değildir.

**[revisetouch.com/scour](https://revisetouch.com/scour)** ·
**[Belgeler](https://revisetouch.com/docs/scour/giris)** ·
**[Sürümler](https://github.com/ReviseTouch/Scour/releases)**

> **Alfa sürüm.** Scour bir Linux makinesinde, 4,8 milyon kayıtlık bir
> indeksle günlük kullanımdadır; ölçümler oradan alınmıştır. Windows derlemesi
> birkaç makinede, macOS derlemesi bir Mac'te çalışmaktadır; testler ikisinde
> de geçer. İndeks biçimi sürümler arasında değişebilir.

```
$ scour "ext:rs size:>10kb dm:7d"
      Kod     5,18 MiB  /home/u/Projeler/Scour/target/release/build/scour-gui/out/main.rs
      Kod     20,1 KiB  /home/u/Projeler/Scour/apps/scour/src/main.rs
      Kod     30,2 KiB  /home/u/Projeler/Scour/apps/scour/src/render.rs
      Kod     24,9 KiB  /home/u/Projeler/ColpanRust/crates/repo_latches/tests/surface_line_budget.rs
      Kod     13,8 KiB  /home/u/Projeler/ColpanRust/crates/command_catalog/tests/panels.rs
1705 içinden 5, 3,27 ms (28000 satır) · daha fazlası için -n 40
```

Uçbirimde komut beş satır basar; boruya yazarken kırk. Sayıyı `-n` belirler.

## Arayüzler

Tek bir servis (`scourd`) indeksi tutar; dört arayüz ona yerel bir soketten
bağlanır ve ayarlarını paylaşır. Aşağıdaki görüntüler aynı anda, aynı sorguyla
(`kind:code dm:7d size:>10kb`), 4,7 milyon kayıtlık bir indekste alınmıştır.

**Komut satırı** — `scour`

![Komut satırında Scour](docs/img/command-line.webp)

**Pencere** — `scour-gui`, yerel bir Slint uygulaması

![Scour penceresi](docs/img/window.webp)

**Tarayıcı** — `scour-web`, tek bir sayfa sunan yerel bir köprü

![Tarayıcıda Scour](docs/img/browser.webp)

**Uçbirim** — `scour-tui`, tam ekran uçbirim arayüzü

![Uçbirimde Scour](docs/img/terminal.webp)

## Performans

`find` her sorguda dosya sistemini baştan yürür. Scour bir kez yürür, indeks
tutar ve değişiklikleri izler. Canlı indekste (4,8 milyon kayıt, diskte
493 MiB), tam gidiş-dönüş olarak — soket, ayrıştırma, arama, sıralama, sayım
ve kırk satır:

| sorgu | ms |
|---|---:|
| `rapor` | 7,9 |
| `size:>10mb` | 7,5 |
| `kind:code dm:7d` | 16,7 |
| `kind:image` (1,6 milyon eşleşme) | 37,3 |

İndeks bellek eşlemelidir: sayfa önbelleğinde yaşar ve çekirdek baskı
altında geri alabilir; arama, indeksin tamamı kadar değil, onlarca megabayt
yerleşik bellek ister. Değişiklik bildirimleri eksiksiz sayılmaz: izlenen bir
kaynak ayrıca günde bir kez, makine sessizken ve tek iş parçacığıyla tam bir
eşitleme geçişi alır; izlenmeyen bir kaynak 30 dakikada bir, yazma sayacı da
yoksa dakikada bir. Ölçümler ve onları üreten komutlar
[docs/MEASUREMENTS.md](docs/MEASUREMENTS.md) dosyasındadır.

## Kurulum

### Hazır sürümle

```bash
tar xzf scour-0.2.0-alpha.14-linux-x86_64.tar.gz
cd scour-0.2.0-alpha.14-linux-x86_64
./install.sh
```

Betik parola istemez. Sekiz ikiliyi `~/.local/bin` altına, menü girdisini ve
simgeyi — SVG çizemeyen paneller için dokuz boyda PNG ile birlikte —
`~/.local/share` altına kurar; GNOME ve KDE'de **Super+F**'yi Scour'a bağlar
(`SCOUR_KEY=ctrl+alt+s` başka bir tuş seçer, `SCOUR_KEY=none` bağlamayı atlar).
Uçbirimde ardından Scour'u oturumunuzla başlatmayı (systemd kullanıcı birimi)
teklif eder ve indeks cevap verene kadar bekler; `--yes` kabul eder,
`--no-service` teklifi atlar, uçbirimsiz bir çalıştırma hiç sormaz. Bu
dosyaları silmek kurulumu geri alır.

Servis çalışmıyorsa arayüz onu kendisi başlatır. Pencere, uçbirim arayüzü ve
tarayıcı köprüsü `scourd`'u önce kendi ikilisinin yanında, sonra `PATH`'te
arar, çıktısı durum dizinindeki `scourd.log`'a gidecek şekilde ayrı bir
oturumda başlatır ve sokete en çok on saniye bekler. systemd gerekmez.
`SCOUR_NO_AUTOSTART=1` bunu kapatır; komut satırı hiçbir şey başlatmaz.

Sürüm ikilileri bir Debian 11 konteynerinde derlenir ve en çok glibc 2.30
ister: Debian 11, Ubuntu 22.04, RHEL 9 ve sonrası. Pencere ayrıca her
masaüstünde bulunan `libfontconfig1`'i ister. Arşiv sıfırdan kurulmuş Ubuntu
22.04 ve Fedora konteynerlerinde kurulup çalıştırılmıştır.

### Debian, Ubuntu ve Fedora paketleri

```bash
sudo apt install ./scour-search_0.2.0.alpha.14-1_amd64.deb      # Debian 11 ve üstü, Ubuntu 22.04 ve üstü
sudo dnf install ./scour-search-0.2.0.alpha.14-1.x86_64.rpm     # Fedora
```

Paketin adı `scour-search`, çünkü Debian ve Ubuntu'da zaten bir `scour` var:
bir SVG küçültücü. 0.2.0-alpha.12'ye kadar bu paketin adı da `scour`'du ve
apt küçültücüyü onun yeni sürümü sandı; `apt upgrade` Scour'u kaldırıp
küçültücüyü kurdu. `scour-search`'ü kurmak eski paketin yerini alır, bunun
olduğu yerde Scour'u geri getirir. İkisinde de `/usr/bin/scour` olduğu için
küçültücü ve Scour birlikte kurulamaz.

İkisi de sekiz ikiliyi taşır: yedisi `/usr/bin`'de, ayrıcalıklı `scour-watch`
`/usr/libexec/scour/` altında; başlatıcılar, menü girdisi, dört boyda simge ve
`/usr/lib/systemd/user/` altında kullanıcı birimi; paket bu birimi her hesap
için açar ve kurulum sırasında açık olan oturumlarda başlatır: servis her
oturumla, o hesabın yetkisiyle çalışır, pencere açık olsun olmasın. Yükseltme
onu yeni ikiliyle yeniden başlatır, paketi kaldırmak durdurur. Bir hesap için
kapatmak `systemctl --user mask scourd.service`, değiştirmek
`systemctl --user edit scourd.service` ile.
Değişiklikleri anında görmek, root isteyen tek adımdır (bkz. [Dosya sistemini
izleme](#dosya-sistemini-izleme)): `sudo /usr/libexec/scour/install-service`.
Paketin neyi nereye koyduğunu `/usr/share/doc/scour-search/PACKAGE-NOTES` anlatır.
Pencerenin çalışırken yüklediği X11 ve Wayland kütüphaneleri zorunlu değil
önerilidir; `--no-install-recommends` bir sunucuda yalnız komut satırını kurar.
Sıfırdan kurulmuş Debian 11, Debian 12, Ubuntu 22.04, Ubuntu 24.04 ve Fedora
konteynerlerinde kurulup çalıştırılmıştır.
`scripts/package` ikisini derlenmiş ikililerden üretir; `cargo-deb`,
`cargo-generate-rpm` ve `rsvg-convert` ister.

### Flatpak

```bash
flatpak install --user flathub org.flatpak.Builder
flatpak run org.flatpak.Builder --user --install --force-clean \
    build-dir packaging/flatpak/com.revisetouch.Scour.yml
flatpak run com.revisetouch.Scour
```

Manifest `packaging/flatpak/` altındadır; Scour henüz Flathub'da değildir.
Kum havuzundaki Scour bütün dosya sistemini indeksler ve arar; pencere,
tarayıcı sayfası ve uçbirim arayüzü çalışır, ancak `fanotify` işareti
koyamadığı için canlı izleme yoktur: servis değişikliği birimin yazma sayacı
oynayınca ve dönemsel eşitleme geçişinde bulur. Küçük resimler çalışma
ortamının taşımadığı bir programı ister. Soket kum havuzunun içindedir; komut
satırına ve MCP sunucusuna `flatpak run --command=scour com.revisetouch.Scour`
ve `flatpak run --command=scour-mcp com.revisetouch.Scour` ile ulaşılır.
Ayarlar ve indeks `~/.var/app/com.revisetouch.Scour/` altında, tarball
kurulumundan ayrı durur. Gerisi `packaging/flatpak/README.md` dosyasındadır.

**Windows.** Sürümde bir zip vardır; içindeki `install.cmd` yönetici izni
istemeden hesaba kurar: dosyaları `%LOCALAPPDATA%\Programs\Scour`'a, Başlat
menüsüne bir girdi, o klasörü de PATH'e. Pencere bir kez Windows ile birlikte
başlasın mı diye sorar. Varsayılan olarak bütün sabit sürücüler indekslenir.
Yönetici izni olmadan her sürücü ilk seferinde klasör klasör yürünür. Ayarlar'da
Scour'u bunun yerine bir Windows hizmeti olarak çalıştıran bir anahtar vardır:
bir kez yönetici izni ister, ondan sonra NTFS sürücüler dosya tablosundan
saniyeler içinde okunur ve değişiklik günlüğünden izlenir. Birkaç Windows
makinesinde çalıştırılmıştır; FAT32 birimleri denenmemiştir.

**macOS.** Henüz sürüm paketi yoktur. Kaynaktan derleyin (aşağıda), ardından
`packaging/macos/make-app.sh` `Scour.app`'i `~/Applications`'a koyar; komut
satırı araçları onun içinde, `Scour.app/Contents/MacOS`'tadır. Bir Apple
silicon Mac'te çalıştırılmıştır. Varsayılan olarak ev klasörü indekslenir;
Mac'in kendi diski ve öbür diskler Ayarlar'dan açılabilir, takılan disk
sorulur. macOS Masaüstü, Belgeler, İndirilenler ve fotoğraf arşivi için birer
kez sorar; o arada geri kalanı indekslenir, bunlar da cevap verilince.
Kendinden imzalı bir derleme macOS için yeni bir programdır, her yeniden
derlemeden sonra yine sorar; bir kez sorulsun diye `make-app.sh --help` iki yol
gösterir. Kısayolu (⌃⌥F) pencere tutar ve pencere bir kez açıldıktan sonra
çalışmaya devam eder: kapatınca ekrandan ve Dock'tan çıkar, kısayol onu anında
geri getirir. Pencere bir kez Scour oturum açılınca başlasın mı diye sorar;
başlarsa görünmeden başlar ve hep çalışır tutulur, kısayol oturum açar açmaz
çalışır. Ayarlar'da anahtarı vardır. Pencerenin tuşları Mac tuşlarıdır: Linux
ve Windows'taki Ctrl yerine ⌘, ekranda Mac işaretleri; macOS'un kendine
ayırdığı (⌘Boşluk, ⌘H, ⌘Tab, F11) ya da Mac'in başka türlü yaptığı yerde (⌥←
kelime kelime, ⌘↑ üst klasör, ⌘⌫ çöpe) başka tuşlar; F1 hepsini gösterir,
menü çubuğu da her birini yaptığı işin yanında.

`scripts/check` testleri burada koşar, öbür iki hedefin derlendiğini denetler.

### Kaynaktan

Gerekenler: Rust 1.95 ya da üstü ([rustup](https://rustup.rs)), `pkg-config`
ve yalnız pencerenin istediği fontconfig geliştirme başlıkları:

| dağıtım | paketler |
|---|---|
| Ubuntu, Debian | `sudo apt install pkg-config libfontconfig1-dev` |
| Fedora | `sudo dnf install pkgconf fontconfig-devel` |
| Arch | `sudo pacman -S pkgconf fontconfig` |

```bash
git clone https://github.com/ReviseTouch/Scour.git
cd Scour
cargo build --release
scripts/release                      # dist/scour-<sürüm>-linux-x86_64.tar.gz üretir
cd dist && tar xzf scour-*-linux-x86_64.tar.gz && cd scour-*-linux-x86_64 && ./install.sh
```

Temiz derleme birkaç dakika sürer. Bir C derleyicisi varsa, pencerenin daha
eski glibc sürümlerinde de çalışması için iki libm simgesini sabitlemekte
kullanılır; yoksa derleme yine tamamlanır. `install.sh` yerine elle kurmak
için: `install -m755 target/release/scour{,d,-gui,-tui,-web,-watch,-mcp,-extractor}
~/.local/bin/` (bu durumda menü girdisi ve kısayol olmaz).

Bir ikilinin glibc tabanını onu derleyen makine belirler; yuvarlanan bir
dağıtımda derlenen tarball Ubuntu 22.04'te açılmaz. `scripts/release-build`
aynı sekiz ikiliyi bir Debian 11 konteynerinde (podman ya da docker)
`target/container/release` altına derler ve her birinin istediği tabanı basar;
`scripts/release --container` onları paketler.

### Klavye kısayolu

Scour'u her kombinasyon açabilir ve bu Scour'un içinden ayarlanır: pencerede
ve tarayıcı sayfasında bir "Klavye kısayolu" satırı var; uçbirimde `scour
hotkey set super+f` aynı işi yapar (`scour hotkey` durumu gösterir, `scour
hotkey clear` kaldırır). Kombinasyon tek bir yazımla yazılır: `super+f`,
`ctrl+alt+s`, `super+F2`. GNOME, Cinnamon, MATE, XFCE, COSMIC, Sway, i3 ve
Hyprland'de (`hyprland.conf` ile ayarlanıyorsa) tuş hemen çalışır, KDE'de bir
sonraki oturum açılışında; Windows'ta ve Mac'te tuşu Scour'un kendisi tutar.
Diğer masaüstlerinde ve Flatpak içinde Scour bağı yazamaz: masaüstünün kendi
klavye ayarlarından elle bağlanacak komutu gösterir, `scour-open` ya da
`flatpak run com.revisetouch.Scour`. Kurucu
Super+F'yi teklif eder (`SCOUR_KEY=ctrl+alt+s` başka bir tuş seçer,
`SCOUR_KEY=none` atlar); pencere ilk açılışta bir kez teklif eder. Tuş
başlatıcıyı çalıştırır, yani en son geçtiğin yüzü açar; Scour açıkken tekrar
basınca ikinci bir kopya başlatmaz, açık pencereyi öne getirir.

Wayland üzerinde GNOME'da bir pencereyi yalnız kabuk öne getirebilir; bu
yüzden Scour tek işi bu olan küçük bir Shell eklentisiyle gelir
(`platform/gnome`). Kurucu ve paketler eklentiyi yerleştirir, tuşu ayarlamak
onu açar; GNOME yeni kurulan bir eklentiyi bir sonraki oturum açılışında
yükler. Eklenti yoksa ya da başka bir masaüstündeyse ikinci basış yine
Scour'u açar; pencere öne gelmek yerine görev çubuğunda işaretlenebilir.

### Dosya sistemini izleme

Linux'ta Scour birim başına bir `fanotify` işaretiyle izler. Maliyet dizin
sayısına bağlı değildir. İşaret koymak `CAP_SYS_ADMIN` ister; `scourd` bu
yetkiyi taşımaz. Ayrı bir yardımcı, `scour-watch`, işaretleri koyar,
tanıtıcıyı devreder, yetkiyi bırakır ve `scourd`'u çalıştırır.

inotify kullanılmaz ve inotify'a düşen bir yol yoktur. inotify, oturumdaki her
programın paylaştığı bir bütçeden dizin başına bir izin ister; bütçe tükenince
ilgisiz programlar hata verir. İşaret yoksa `scourd`, birimin yazma sayacı
değişince o birimi yürüyerek eşitler; hiçbir değişiklik kaybolmaz, ancak geç
görünür. Ağ ve FUSE bağlarının yazma sayacı yoktur; onlar işaret ister.

```bash
sudo bash packaging/install-service.sh [--user AD] [KÖK...]   # arşivden ya da kaynaktan
sudo /usr/libexec/scour/install-service [--user AD] [KÖK...]  # paketten
systemctl start scour@<kullanıcı>.service
```

Sistem birimi bir şablondur, hesap başına bir örnek çalışır.
`scour@hasan.service`, `/etc/scour/hasan.conf` dosyasındaki dosya sistemlerini
(kurucuya verilen kökler, varsayılan `/home`) işaretler, o hesaba düşer ve
`scourd`'u onun adına çalıştırır; yani bir örnek yalnız hesabının okuyabildiğini
indeksler ve soketi o hesabın kendi çalışma dizinindedir. Hesap `sudo`'yu
çalıştıran kullanıcıya varsayılır. Kurucu yardımcıyı root'a ait
`/usr/local/libexec/scour` altına koyar (paketinki zaten root'a ait olarak
`/usr/libexec/scour` altındadır), şablonu ve her hesabın yalnız kendi
örneğini parolasız başlatıp durdurmasına izin veren, başka hiçbir şeye izin
vermeyen bir polkit kuralı kurar. İkinci bir kişi için `--user` ile yeniden
çalıştırın; eski tek kullanıcılı `scour.service` kendiliğinden taşınır.
Kurmadan önce iki dosyayı da okuyun. O hesabın kullanıcı birimi etkinse kurucu
kapatılana kadar reddeder: `systemctl --user disable --now scourd.service`.

İşaret bütün bir dosya sistemini kapsar. Bu yüzden birkaç kişinin paylaştığı
bir makinede bir örneğe, işaretli dosya sisteminin herhangi bir yerinde —
hesabının okuyamadığı klasörler dahil — oluşturulan, değişen ya da silinen
dosyaların adları bildirilir; yolları ve içerikleri değil. Yürüdüğü bir
klasörün altına yerleştiremediği her olayı atar, ama o adlar belleğinden
geçer. Tek kişilik makinede bu bir şey değildir; paylaşılan makinede önce
tartın.

### Ayarlar

Ayarlar `~/.config/scour/config.toml` dosyasındadır; `scour where` her şeyin
nerede durduğunu yazar. Dosya yoksa Scour ev dizininizi indeksler. Her
`[[source]]` birlikte indekslenen bir klasör kümesidir ve herhangi birini
yazmak bu varsayılanın yerini alır; ev dizinini de yazın:

```toml
[[source]]
name = "home"
roots = ["/home/siz"]

[[source]]
name = "veri"
roots = ["/mnt/veri", "/srv/medya"]
```

Değişen dosyayı okuması için servisin yeniden başlaması gerekir. Bir yüz
başlattıysa `scour stop`, ardından herhangi bir yüz yeter; systemd altında
birimi yeniden başlatın — `systemctl --user restart scourd`, sistem birimi
için `systemctl restart scour@<siz>.service`; çünkü bir yüzün başlattığı
servisin izlemek için işareti yoktur. Sistem birimi yalnız
`/etc/scour/<siz>.conf` dosyasında adı geçen dosya sistemlerini işaretler:
başka bir diskteki kaynak, kurucu o kökle yeniden çalıştırılana kadar o diskin
yazma sayacı oynadıkça yürünür.
Atlama listeleri indekse neyin girmediğini belirler; beklenen bir dosya
çıkmıyorsa önce oraya bakın.

## Sorgu dili

Boşluk VE, `|` VEYA, `!` DEĞİL; tırnak tam ifade, `*` ve `?` joker,
`alan:değer` alan süzgeci. Alan adları Türkçe de yazılabilir (`tür:kod`).

```
rapor ext:pdf dm:30d          adında "rapor" geçen, son 30 günde değişmiş PDF'ler
*.log size:>100mb             100 MB'den büyük günlük dosyaları
under:~/Projeler *.rs         bir dizinin altındaki bütün Rust dosyaları; ~ ev dizinin
path:src ext:rs !test         src altındaki Rust dosyaları, testler hariç
kind:image dm:today           bugün değişen görseller
```

`scour syntax` başvuruyu basar. Arama büyük/küçük harfe duyarsızdır; `i`, `ı`,
`I` ve `İ` tek harf sayılır. Ayrıştırma hata vermez: tanınmayan bir alan metin
olarak aranır, `scour explain "<sorgu>"` sorgunun nasıl okunduğunu gösterir.

## Rapor

Rapor bir klasör için "baytlar nerede" sorusunu cevaplar ve her yüz aynı resmi
aynı sayılardan çizer: kapsamın baytlarını yaşa göre gösteren bir şerit ve
efsanesi; baytların nerede olduğunu gösteren bir şerit, en ağır klasörler ve
kalanı; sonra klasör başına bir satır, adın arkasında payı, kendi yaş şeridi,
boyutu, payı ve dosya sayısı; türler için altı dilim ve kalanı gösteren, efsanesi
aramayı `kind:` ile açan bir halka; ve çubuk olarak en büyük dosyalar. Pencere ve
tarayıcı sayfası bunları piksel, uçbirim yüzü blok hücreleriyle çizer; uçbirimde
`scour du` ve `scour facets` de şeridi ve çubukları çizer, boruya yazarken her
zamanki tabloyu basar. Paylar tek bir crate'ten gelir, `scour-chart`; efsane
yüze tamamlanacak şekilde yuvarlar ve sayfanın JavaScript kopyası her test
koşusunda onunla karşılaştırılır.

## Yinelenen dosyalar

Tarayıcı yüzünün rapor sekmesi aynı boyuttaki dosyaları, en çok yer
kazandıracak grup başta olmak üzere listeler: her grup, biri dışında hepsini
silmenin ne boşaltacağını söyler; başlık grupları toplar ve okunarak aynı
oldukları kanıtlandı mı, yoksa yalnız boyutları mı aynı, onu belirtir. Boyut
eşleşmesiyle hiçbir şey silinmez. Her grupta bir kopya "tut" işaretini taşır,
varsayılan olarak en yenisi; "Diğer N tanesini çöp kutusuna taşı" yalnız
"Okuyarak doğrula" o grubu kanıtladıktan sonra açılır, bir kez sorar ve
masaüstünün çöp kutusuna gönderir, asla doğrudan silmez. Her yolun arama
listesindeki menüsü vardır. Bir dosyanın birden çok adı (sabit bağlantılar)
kopya değil tek dosyadır: grupta tek adla yer alır.

## MCP sunucusu

`scour-mcp`, on iki salt-okunur araçlı bir Model Context Protocol sunucusudur.
Her cevap sınırlıdır ve kesildiğinde bunu söyler: `scour_tree` bir milyon
girdili dizini on girdili kadar hızlı listeler ve kaç girdiyi dışarıda
bıraktığını bildirir; `scour_count` listelemeden sayar; `scour_facets` bir
dosya kümesini türe, uzantıya ya da dizine göre özetler; `scour_sources` hangi
yolların indekste olduğunu ve hangi klasörlerin kuralla dışarıda bırakıldığını
söyler; `scour_disk_usage` indeksin tuttuğunu tartar ve tutmadığını adıyla
bildirir, atlanan bir klasör asla boş diye gösterilmez; klasörün hangi diskte
olduğunu ve o diskte ne kadar boş yer kaldığını da söyler. Yeniden tarama, bakım ve kapatma protokolde
vardır, modele açılmaz.

`scour mcp-config` istemci için yapılandırmayı ve gideceği dosyayı basar:

| istemci | komut |
|---|---|
| Claude Desktop | `scour mcp-config` → `claude_desktop_config.json` |
| Claude Code | `scour mcp-config --for claude-code` → bir `claude mcp add` komutu |
| Codex | `scour mcp-config --for codex` → `~/.codex/config.toml` |
| Cursor | `scour mcp-config --for cursor` → `~/.cursor/mcp.json` |
| Gemini CLI | `scour mcp-config --for gemini` → `~/.gemini/settings.json` |
| VS Code | `scour mcp-config --for vscode` → `.vscode/mcp.json` |

`scourd` çalışıyor olmalıdır; MCP sunucusu da diğer arayüzler gibi onun bir
istemcisidir.

## Mimari

Birden fazla katmanın bağımlı olduğu tek crate `scour-core`'dur — tipler ve
trait'ler.

```
   scour (CLI)   scour-mcp   scour-web   scour-gui   scour-tui
        └─────────────── scour-proto ───────────────┘
                              │
                          scour-ipc          yerel soket, NDJSON
                              │
                           scourd            somut tiplerin adlandırıldığı tek yer
                              │
                        scour-engine         Box<dyn Source>, Arc<dyn Index>
                              │
         ┌─────────────── scour-core ───────────────┐
         │             tipler + trait'ler           │
  scour-index-native   scour-source-fs   scour-query   scour-config   scour-i18n
```

Motor, kaynağı ve indeksi trait'ler üzerinden alır ve somut tiplerini
bilmez; indeks gerçeklemesini değiştirmek `scourd`'da tek satırlık bir
değişikliktir. İndeks satırları en yeniden başlayarak saklar, gösterilen
metni sıralı sütunların dışında tutar ve her üst dizini bir terim olarak
indeksler; bir alt ağacı silmek tek işlemdir. Test paketi her sorgu şeklini
kaba kuvvetle çalışan bir başvuru gerçeklemesiyle karşılaştırır.

Ayrıntı: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md); dosya türü
sınıflandırması: [docs/TAXONOMY.md](docs/TAXONOMY.md). (Belgeler İngilizcedir.)

## Gizlilik

Scour hiçbir ağ bağlantısı kurmaz, hiçbir yere bir şey göndermez. Servis
çalışma dizininizdeki bir sokette dinler. Tarayıcı köprüsü yalnız 127.0.0.1'de
dinler, her çalıştırmada yeniden üretilen bir jeton olmadan hiçbir şeye cevap
vermez, `Origin`'i ya da `Host`'u kendisi olmayan ya da Linux'ta başka bir
hesabın sürecinden gelen isteği reddeder ve sayfasını sayfanın kendi
betiğinden başka betik çalıştırmayan bir politikayla sunar.
Sormadan hiçbir şey silinmez: menüler dosyaları masaüstünün çöp kutusuna
taşır, "Kalıcı olarak sil" önce sorar. MCP sunucusunun araçları yalnız okur.

## Diller

Kaynak dili İngilizcedir. Çeviriler `lang/` altındaki gettext kataloglarıdır,
ikililere derlenir ve İngilizce metinle anahtarlanır. `SCOUR_LANG=tr scour
status` tek bir çalıştırma için dil seçer. Gelen diller: İngilizce, Türkçe.

## Lisans

MIT ya da Apache-2.0, tercihinize göre.
