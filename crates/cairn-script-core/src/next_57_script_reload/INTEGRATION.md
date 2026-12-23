# Zadanie 57 · transakcyjne przeładowanie natywnych skryptów Cairna

Moduł jest odłączony od kompilacji workspace. Pliki `lib.rs`, manifesty i istniejący runtime pozostały bez zmian. Poniższe kroki opisują przyszłe podłączenie do edytora.

## Punkty styku

- W repozytorium kontrakt SDK zawiera `cairn-script-core/src/scripting.rs`. Moduł używa jego `ScriptVTable`, `ScriptTickContext`, `ScriptTransformDelta` i `CAIRN_SCRIPT_ABI_VERSION`. Z `script_host.rs` korzysta z `ScriptFingerprint`. Zmiana samego czasu modyfikacji nie powoduje przeładowania.
- `cairn-editor/src/script_runtime.rs` ładuje osobną kopię DLL na encję i wywołuje symbole SDK. `windows.rs` obsługuje ten układ oraz eksport `cairn_script_vtable()` z `panels/code_editor.rs`. Wymaga potwierdzenia wersji ABI i obecności funkcji aktualizacji. Wywołania startu i zniszczenia są opcjonalne.
- `ScriptHostVTable` z `script_host.rs` ma inne sygnatury, statusy i kontekst. Nie wolno konwertować go do tabeli SDK. Zastąpienie wpisu w `ScriptDispatchTable::register` zamyka stare instancje przed sprawdzeniem pierwszej aktualizacji nowej wersji.
- `cairn-scripting` odpowiada za manifesty, rejestr i kompilację. Slot przyjmuje gotowy plik wynikowy. Edytor w `EditorState::compile_rust_script` wywołuje obecnie `rustc` w tle. W czasie `is_compiling_script` pomiń odczyt budowanego pliku i aktualizuj stare instancje. Po odebraniu sukcesu z `script_build_rx` zaplanuj odczyt na granicy klatki. Po błędzie kompilacji pozostaw działającą generację i pokaż diagnostykę. Ta sama zasada obowiązuje przy użyciu `ScriptManifest::compile`.
- `cairn_scene::scene::ScriptComponent` przechowuje nazwę i flagę aktywności. Pozycja, obrót, skala i `play_elapsed` pozostają własnością edytora. Prywatny stan DLL wymaga współpracy skryptu opisanej niżej.

## Podłączenie w osobnej zmianie

1. W głównym module `cairn-script-core` udostępnij `pub mod next_57_script_reload;`. Edytor ma już zależność od tego crate'a.
2. W `EditorState` na Windows przechowuj jeden `ScriptSlot<NativeDll>` na ścieżkę skryptu. W `load_play_scripts` wykorzystaj obecny wybór włączonych encji, grupując je po skrypcie. Do `ScriptSlot::new` przekaż zaufaną ścieżkę `scripts/out/<nazwa>.dll`. Dla tych encji pomiń stary loader i starą pętlę wywołań. Pierwsza aktywna klatka uruchomi skrypt. Ponowne wywołanie `load_play_scripts` w czasie gry czyści instancje i zeruje czas, więc do przeładowania służy sam slot.
3. W `render_frame` po zwiększeniu `play_elapsed` i przed zmianą sceny zbuduj po jednym bieżącym `ScriptTickContext` na aktywną encję skryptu. Wstrzymaj zmiany listy encji do końca kroku. Sprawdzaj plik na początku gry, po udanej kompilacji lub zgodnie z `ScriptingPrefs::hot_reload_enabled` i `hot_reload_poll_ms`. Użyj pierwszej klatki po wznowieniu gry, jeśli skrypt zmienił się podczas pauzy.
4. Nowa encja w pełnej grupie wymusza przygotowanie generacji. Po rzeczywistym odpięciu encji wywołaj `detach(id)`. Brak kontekstu nadal podpiętej encji jest błędem. Przy zatrzymaniu gry usuń sloty na głównym wątku. `Drop` wywołuje zamknięcie każdej rozpoczętej instancji przed zwolnieniem biblioteki.
5. Dla każdego zwróconego ID zastosuj raz `position_offset` i `rotation_offset_deg` przez dodawanie oraz `scale_mul` przez mnożenie, jak w obecnym `render_frame`. Zbierz wyniki całej grupy przed zapisem do sceny. W logu błędu podaj ścieżkę slotu oraz `ReloadError` z etapem i ID encji, jeśli jest dostępne.

Przykład dla pełnej grupy o stałych powiązaniach na Windows. Obowiązuje kontrakt bezpieczeństwa opisany w dalszej części.

```rust
use cairn_script_core::{ScriptTickContext, ScriptTransformDelta};
use cairn_script_core::next_57_script_reload::{
    NativeDll, ReloadError, ScriptSlot, Stage, StatePolicy,
};

unsafe fn run_group(
    slot: &mut ScriptSlot<NativeDll>,
    frame: &[ScriptTickContext],
    poll: bool,
) -> Result<Vec<(u64, ScriptTransformDelta)>, ReloadError> {
    if poll || slot.generation() == 0 {
        // SAFETY: tylko zaufany kod projektu spełniający kontrakt modułu.
        match unsafe { slot.try_reload_dll(frame, StatePolicy::Preserve) } {
            Ok(Some(commit)) => return Ok(commit.deltas),
            Ok(None) => {}
            Err(e) if slot.generation() == 0
                || matches!(e.stage, Stage::Bindings | Stage::Context) => return Err(e),
            Err(e) => eprintln!("Przeładowanie odrzucone. {e}"),
        }
    }
    frame.iter().map(|&ctx| {
        slot.update(ctx).map(|delta| (ctx.entity_id, delta))
    }).collect()
}
```

`Ok(Some(commit))` zawiera wynik rzeczywistego pierwszego kroku nowej wersji. Powtórne wywołanie `update` w tej samej klatce wykonałoby skrypt dwukrotnie. Przy braku zmiany albo odrzuconej wersji poprzednia generacja jest gotowa wykonać ten krok. Jeśli zawiedzie pierwsze ładowanie, slot pozostaje pusty. Przy dołączaniu nowej encji obsłuż ją po sukcesie transakcji, a do poprzedniej generacji kieruj tylko już związane ID.

## Granice transakcji

Operacja obejmuje jeden skrypt i wszystkie jego encje. Zestaw kontekstów musi być niepusty, unikalny po ID i zgodny z ABI. Każda nowa instancja dostaje te same odczytane bajty w osobnej kopii. Moduł sprawdza umowy wszystkich instancji przed wywołaniem startu. Następnie dla każdej encji kolejno pobiera zgodny stan, uruchamia kandydata, odtwarza dane i wykonuje jeden krok. Odrzuca również skończone delty, po których obliczony transform byłby nieskończony.

Po ponownym sprawdzeniu zawartości pliku pojedyncza podmiana obejmuje instancje, numer generacji i odcisk pliku. Stare instancje kończą pracę dopiero potem. Błąd przed podmianą zwalnia kandydatów i odrzuca wszystkie ich delty. Numer i odcisk pozostają bez zmian, więc można ponowić próbę z tym samym plikiem. Zmiana pliku po ostatnim odczycie zostanie wykryta przy kolejnym sprawdzeniu. Odcisk służy do wykrywania zmian, nie weryfikuje pochodzenia kodu.

### Opcjonalny zapis stanu

Dotychczasowe skrypty SDK bez dodatkowych eksportów nadal dostają bieżący kontekst sceny. Ich prywatne zmienne statyczne rozpoczynają nową generację od wartości początkowych. Trzy poniższe symbole to rozszerzenie tego modułu. Przykładowa implementacja znajduje się w `fixture.rs`. Skrypt powinien udostępniać cały zestaw albo pominąć go w całości.

| Eksport C | Sygnatura i wynik |
| --- | --- |
| `cairn_reload_layout_v1` | `() -> StateLayout`, struktura `#[repr(C)]` z polami `schema: u64`, `bytes: usize` w tej kolejności |
| `cairn_reload_save_v1` | `(entity: u64, out: *mut u8, len: usize) -> usize`, odczytuje stan bez mutacji i zwraca dokładną liczbę zapisanych bajtów |
| `cairn_reload_restore_v1` | `(entity: u64, input: *const u8, len: usize) -> i32`, zwraca zero po powodzeniu |

Schemat musi być niezerowy i stały przez życie instancji. Przy zmianie formatu nadaj nowy identyfikator. Rozmiar wynosi od jednego bajtu do 1 MiB na encję. Transfer wymaga identycznego schematu i rozmiaru dla tego samego ID w obrębie slotu. Kopiuj dane w ustalonym formacie bez wskaźników, uchwytów, struktur zawierających pamięć sterty ani zależności od układu obiektów Rust. Bufory są własnością hosta i są ważne wyłącznie w czasie wywołania.

Domyślne `StatePolicy::Preserve` odrzuca utratę wcześniej eksportowanego stanu. `ResetIncompatible` pozwala jawnie zainicjować niezgodne instancje od zera. Lista `Commit::reset` zawiera ich ID, a `Commit::restored` potwierdza poprawne transfery. Błąd zapisu lub odtwarzania zgodnego stanu odrzuca całą próbę przy obu ustawieniach.

### Ograniczenia

- `try_reload_dll` jest funkcją `unsafe`. Używaj wyłącznie zaufanego kodu, zależności i katalogu. Sygnatury muszą odpowiadać ABI. Loader wykonuje kod inicjalizacji DLL już podczas ładowania. Oddzielne kopie wymagają zapisu w katalogu wynikowym i tymczasowo zwiększają zużycie pamięci.
- Kandydaci muszą izolować stan od starej generacji i pozostałych encji. Callbacki nie mogą wykonywać nieodwracalnych operacji podczas przygotowania, przechowywać przekazanych adresów ani pozostawiać wątków pracujących po zamknięciu. Dotyczy to również współdzielonych zależności i funkcji niszczenia.
- Transakcja obejmuje wykrywalne błędy do końca pierwszego kroku. ABI SDK nie raportuje błędu z `on_start`. Awaria procesu, przekroczenie granicy ABI, zawieszenie kodu natywnego i zewnętrzne skutki uboczne nie podlegają wycofaniu. Kolejne kroki aktywnej generacji są zwykłymi aktualizacjami.
- Funkcja `try_reload` przyjmuje też własny loader implementujący `Module`. Dostarczony loader natywny działa na Windows. Mechanizm nie zmienia wykonania grafów `VisualScript`, nie dodaje obserwatora plików ani automatycznej kompilacji.

## Lekki test bez Cargo

W PowerShell w tym katalogu uruchom `.\check.ps1`. Skrypt wykorzystuje `rustc` z edycją 2024 oraz już zbudowane biblioteki z `target/gameplay-script-integration/debug/build`. Parametr `-Dependencies` wskazuje alternatywny katalog z jednym zgodnym zestawem `glam`, `serde`, `serde_json`, makrami i ich zależnościami. Potrzebny jest linker Windows. Pliki robocze powstają w nowym podkatalogu `.check-*` i są usuwane po próbie.

`isolated.rs` wczytuje rzeczywiste pliki `../scripting.rs` i `../script_host.rs`. Filtr `next_57_` uruchamia dziewięć testów modułu i dwa testy Windows. Dwie małe DLL zbudowane z `fixture.rs` korzystają z bieżących źródeł `cairn-sdk`. Wersja 1 używa `export_script!`, wersja 2 zwraca `ScriptVTable`. Wynik `TRACE` zawiera krok, ID encji, zdarzenie, aktywną generację, pozycję X oraz prywatny licznik aktualizacji w DLL.

W kroku 7 błąd drugiej encji powoduje wycofanie całej zmiany. Obie encje nadal pracują na generacji 2 z licznikiem 7. W kroku 9 ta sama wersja kodu przechodzi walidację i staje się generacją 3 z licznikiem 9. [Wykres z izolowanego testu DLL](Cairn57-przebieg-testu-DLL.png) pokazuje dane z tych wywołań. Testy nie uruchamiają edytora.
