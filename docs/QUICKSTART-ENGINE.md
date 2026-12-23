# Szybki start z Cairn Engine

Polecenia poniżej uruchamiaj w PowerShellu z głównego katalogu repozytorium. Używają istniejących plików EXE z `target\debug`. Jeśli masz pliki z `target\release` albo z rozpakowanej dystrybucji, podmień ścieżkę do programu. Gdy potrzebujesz świeżego EXE, możesz zbudować pojedynczy pakiet, np. `cargo build --locked -j 1 -p cairn-editor`. Pakiety pozostałych programów to `cairn-hub`, `cairn-app` i `cairn-mcp`.

## Otwórz projekt w edytorze

```powershell
.\target\debug\cairn-editor.exe --project .\examples\stone-arch
```

`--project` przyjmuje katalog lub ścieżkę do manifestu `project.cairn`. Manifest to JSON. Jego pole `entry_scene` wskazuje plik startowy względem katalogu projektu. W przykładzie **Stone Arch** jest to `arch.cairn`, a model bramy znajduje się w `assets/arch.glb`. [Manifest przykładu](../examples/stone-arch/project.cairn) · [Scena przykładu](../examples/stone-arch/arch.cairn)

| Zadanie | Obsługa w edytorze |
| --- | --- |
| Zaznacz i edytuj obiekt | Wybierz go w **Hierarchy** lub kliknij w widoku **Scene**. W **Inspector** ustaw transformację, materiał lub komponenty przez **Add Component**. |
| Ustaw widok | Przytrzymaj prawy przycisk myszy w **Scene** i użyj myszy, `WASD` oraz `Q` / `E`. `Shift` przyspiesza ruch. `F` kadruje zaznaczenie, `Home` całą scenę. |
| Przesuń, obróć lub przeskaluj obiekt | Puść prawy przycisk myszy i wybierz `W`, `E` albo `R`. Przeciągnięcie encji na inny obiekt w **Hierarchy** zmienia rodzica. |
| Sprawdź zachowanie sceny | Użyj **Play** na górnym pasku. W trybie **Game** działa sterowanie `WASD`, skok spacją i obrót myszą z wciśniętym prawym przyciskiem. `Esc` kończy **Play** i przywraca kopię sceny sprzed symulacji. |
| Zapisz zmiany | Zatrzymaj **Play** i naciśnij `Ctrl+S`. Gwiazdka przy nazwie wskazuje niezapisane zmiany bieżącego dokumentu. |

Bez `--project` edytor otwiera `MainScene.cairn` w katalogu roboczym. W pustym katalogu roboczym zaczyna od sceny demonstracyjnej. Błąd odczytu manifestu lub sceny przy starcie otwiera **READ-ONLY RECOVERY**, który blokuje zapis. Po naprawie sceny otwórz ją ponownie z **Project** lub wybierz **File → Open project entry scene**. Po naprawie manifestu otwórz ponownie projekt. [Kod otwierania i zapisu scen](../crates/cairn-editor/src/documents.rs)

## Utwórz projekt i scenę

1. Uruchom `.\target\debug\cairn-hub.exe`. W **New Project** podaj nazwę i katalog, wybierz **3D Cairn Demo**, **Empty 3D World** (z podłożem) albo **Playground** (kamera, obrażenia, checkpoint i spawner), a potem kliknij **Create & Open Project**. Szablon tworzy `project.cairn`, `scenes/main.cairn_scene.json` i katalog `assets/`.
2. W edytorze użyj **GameObject → Create Empty**, **3D Object → Cube**, **Light → Point Light** lub **Camera**. Dla kamery startowej **Play** zaznacz **Main Camera** w komponencie **Camera**. Zapisz scenę przez `Ctrl+S`.
3. Aby utworzyć drugą scenę, skopiuj zapisaną scenę w obrębie projektu pod nową nazwą, np. `scenes/level-02.cairn`. Otwórz kopię dwuklikiem w **Project** albo przekaż `--scene scenes/level-02.cairn` przy uruchomieniu edytora z `--project`. Edytor wymaga ścieżki sceny względnej wobec projektu. W **Project** otwiera zarówno `.cairn`, jak i `.cairn_scene.json`. Przy przełączaniu sceny z niezapisanymi zmianami możesz wybrać **Save and open**, **Discard and open** lub **Cancel**. `Ctrl+S` zapisuje bieżącą scenę. Aby zmienić scenę startową projektu, ustaw `entry_scene` w manifeście.

**File → New Demo Scene** podstawia demo w otwartym dokumencie. Następny zapis trafi pod jego dotychczasową ścieżkę. Użyj tej pozycji na przygotowanej kopii, jeśli chcesz zacząć drugi poziom od demo. [Szablony projektów](../crates/cairn-tools/src/project.rs) · [Kod edytora](../crates/cairn-editor/src/main.rs)

## Dodaj zasoby

1. Wyeksportuj statyczny model jako binarny **glTF 2.0 (.glb)** z trójkątami, normalnymi i pierwszym zestawem UV. Do GLB dołącz tekstury PNG lub JPEG. Renderer obsługuje mapy koloru bazowego, metallic-roughness (kanał G dla roughness i B dla metallic) oraz normalnych w przestrzeni stycznej.
2. W edytorze z otwartym projektem upuść plik GLB z Eksploratora na okno. Edytor sprawdzi plik i skopiuje go do `assets/`. Jeśli nazwa jest już zajęta, import zgłosi błąd. Możesz też umieścić model bezpośrednio w `assets/` i przejść do tego folderu w panelu **Project**.
3. Wybierz kartę modelu i kliknij **Add to scene**, aby wstawić model przy `X=0`, `Z=0` z podstawą na wysokości `Y=0`. Przeciągnij kartę na widok **Scene**, aby wybrać miejsce. `F` przybliża zaznaczenie. Po ponownym eksporcie GLB użyj **Reload models**, aby odświeżyć siatkę i miniaturę.
4. Zapisz scenę. W `mesh_path` zapisuje się ścieżka względem katalogu projektu, np. `assets/arch.glb`. Przenosząc projekt, zabierz plik modelu razem ze sceną.

Dla dźwięku umieść plik WAV w `assets/`, dodaj **Audio Source**, podaj względną ścieżkę w **Clip path** i zaznacz **Play On Awake**. **Play** uruchamia taki klip z ustawioną głośnością i opcją **Loop**. Informacje o brakującym pliku lub błędnym formacie znajdziesz w **Console**.

Import scala aktywne węzły GLB w jeden model, zachowując ich transformacje w geometrii. Render obsługuje statyczną geometrię i osadzone mapy na `TEXCOORD_0`. Import zgłasza pomijane animacje, skinning i morph targets. Obrazy z URI są pomijane na rzecz współczynników materiału. Wymagane rozszerzenia glTF i sparse accessors powodują błąd importu. [Przykład Stone Arch i ustawienia Blendera](../examples/stone-arch/README.md) · [Kod importera](../crates/cairn-render/src/gltf_import.rs)

## Uruchom player lub symulację

```powershell
.\target\debug\cairn-app.exe --project .\examples\stone-arch
```

Tryb okienkowy `cairn-app` pokazuje scenę z kamery swobodnej. `WASD` porusza kamerą, `Q` / `E` zmienia wysokość, prawy przycisk myszy steruje obrotem, a `Esc` zamyka okno. Fizykę i przebieg `PlaySession` sprawdzisz przez `--simulate`, a sterowanie postacią i odsłuch w **Play** edytora.

```powershell
.\target\debug\cairn-editor.exe --project .\examples\stone-arch --scene arch.cairn --screenshot "$env:TEMP\cairn-editor.png"
.\target\debug\cairn-app.exe --project .\examples\stone-arch --scene .\examples\stone-arch\arch.cairn --screenshot "$env:TEMP\cairn-player.png"
.\target\debug\cairn-app.exe --project .\examples\stone-arch --simulate 120 --report-bodies
```

- `--scene` playera jest ścieżką do pliku względem **katalogu roboczego** lub ścieżką absolutną. Zachowaj `--project`, aby tekstury i modele odwoływały się do właściwego katalogu. Przy błędzie odczytu player może przejść do sceny startowej projektu lub demo. Sprawdź log, gdy widzisz inną scenę.
- `--screenshot` zapisuje PNG i kończy proces. Edytor renderuje swój interfejs z widokiem sceny przy użyciu ukrytego okna. Player renderuje samą scenę poza ekranem w rozdzielczości 1280 × 720. Obie ścieżki wymagają adaptera wgpu.
- `--simulate 120` wykonuje 120 kroków przy 60 Hz i drukuje raport JSON na stdout bez GPU. `--report-bodies` dodaje światowe pozycje i prędkości brył z solvera. Dla **Stone Arch** pole `entity_count` wynosi `2`, a `bodies` jest pustą tablicą. Aby zapisać miks stereo 48 kHz, dodaj `--audio-out take.wav` ze ścieżką do nowego pliku. Zasoby audio muszą być w obrębie projektu lub katalogu sceny, jeśli pomijasz `--project`. Do nagrania sygnału użyj sceny z aktywnym **Play On Awake**. Opcje raportu brył i WAV wymagają `--simulate`. [Kod playera](../crates/cairn-app/src/main.rs) · [Kod miksu offline](../crates/cairn-app/src/sim_audio.rs)

## Uruchom MCP przez stdio

W kliencie MCP ustaw transport **stdio** i podaj pełną ścieżkę do `cairn-mcp.exe` jako polecenie bez argumentów. Proces utrzymuje własną scenę w pamięci. Odbiera i wysyła po jednym obiekcie JSON-RPC na linię na stdin i stdout. Logi trafiają do stderr. Przy wywołaniach względne ścieżki są liczone od katalogu roboczego procesu. Do renderowania modeli ze względnym `mesh_path` ustaw katalog roboczy procesu na katalog projektu. Dla **Stone Arch** ustaw go na `examples/stone-arch`, a następnie wywołaj `load_scene` z `path` równym `.`.

Poniższa próba wczytuje i diagnozuje **Stone Arch** z katalogu repozytorium.

```powershell
@(
    '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"cairn-quickstart","version":"1.0"}}}'
    '{"jsonrpc":"2.0","method":"notifications/initialized"}'
    '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"load_scene","arguments":{"path":"examples/stone-arch"}}}'
    '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"scene_diagnostics","arguments":{}}}'
) | & .\target\debug\cairn-mcp.exe
```

Oczekuj nazwy serwera `cairn-mcp` w odpowiedzi `initialize` oraz `isError: false` dla obu wywołań. Dane narzędzi przychodzą jako tekst JSON w `result.content[0].text`. W diagnostyce przykładu powinny być dwie encje i `healthy: true`.

| Co chcesz zrobić | Narzędzie |
| --- | --- |
| Sprawdzić aktualny zestaw narzędzi i argumenty | Metoda `tools/list` |
| Wczytać projekt lub plik sceny, przejrzeć hierarchię | `load_scene(path)`, `scene_tree()` |
| Utworzyć projekt z szablonu | `create_project(path, name, template?)` z `demo` lub `empty` i nowym katalogiem |
| Edytować i zapisać scenę | `entity_spawn`, `entity_set_transform`, `save_scene(path?)`. Podaj ścieżkę dla nowego pliku. Pominięcie jej zapisuje pod bieżącą, wcześniej wczytaną lub zapisaną ścieżką. Zapisany plik otwórz w edytorze. |
| Uzyskać PNG bez otwierania edytora | `render_frame(width, height, output_path, shading_mode?)` lub `agent_camera_render` dla niezależnej kamery. Render wymaga adaptera wgpu. |

`step_frames` zwiększa czas i licznik klatek serwera. Do rzeczywistych kroków fizyki użyj `cairn-app --simulate`. [Kod serwera MCP i schematy narzędzi](../crates/cairn-mcp/src/main.rs)

## Funkcje częściowe i planowane

- **Częściowa obsługa paczek**. Edytor zapisuje `.carin` i `.cepak`. Player może otworzyć scenę z `.carin`, a modele nadal rozwiązuje z katalogu na dysku. Odczyt `.cepak` raportuje zasoby w logu.
- **Planowane** są m.in. import FBX i EXR, graf materiałów i strumieniowanie świata. [Roadmapa](ROADMAP.md)

## Weryfikacja

Istniejące pliki EXE wyrenderowały **Stone Arch** w edytorze (1480 × 900) i playerze (1280 × 720). Player wykonał 120 kroków tej sceny. W dodatkowej scenie testowej raport zwrócił pozycję i prędkość jednej bryły, a nagranie zawierało sygnał stereo 48 kHz. MCP odpowiedział na `initialize`, `tools/list`, `load_scene` i `scene_diagnostics`. Metadane Cargo potwierdziły nazwy czterech pakietów. Operacje interaktywne w Hubie i edytorze sprawdzono w źródłach. Weryfikacja przebiegła bez kompilacji.
