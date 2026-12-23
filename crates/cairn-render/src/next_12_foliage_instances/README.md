# Roślinność w rendererze CairnEngine

## Podłączenie do runtime

1. W `cairn-render/src/lib.rs` udostępnij `pub mod next_12_foliage_instances;`.
   W `SceneRenderer::new` dołącz `WGSL` z tego modułu raz, po znaku nowej linii,
   do `forward_source::source(transport.is_some())`, przed kompilacją modułu sceny.
   Zachowaj ten sam shader dla zwykłych siatek. Utwórz i przechowaj
   `FoliageRenderer::new(device, &shader, &camera_buffer, &shadow_bind_group_layout, &materials.layout, &contact.output, crate::experimental_postfx::SCENE_FORMAT)`.
   Grupa 0 roślin zawiera kamerę i wiatr pod wiązaniami 0 i 1. Grupy 1–3 pozostają wspólne.
2. Przy wczytaniu lub zmianie fragmentu terenu wywołaj po stronie runtime
   `FoliageScatterComponent::generate_chunk_instances`. Dla każdego wyniku i części
   siatki utwórz `Placement`. Użyj `p.to_transform(layer.align_to_normal)`,
   koloru, roughness i metallic z części oraz AO i flag PBR z hosta. Przesuń
   lokalny punkt zakotwiczenia do początku układu przed transformacją, jeśli wymaga tego model.
   Wszystkie części rośliny muszą mieć wspólne `ImportedMesh::bounds()`, fazę
   (np. `p.color_tint`) i elastyczność 0–1. Wariant `p.variant` wybiera zasoby.
   Każdy `BatchKey` ma wskazywać dokładnie jeden zestaw siatki, zakresu indeksów,
   materiału i LOD. Zachowaj wynik `FoliageChunk::upload(device, placements)?`.
   Pusty fragment zwraca `None`. Ostatni wiersz macierzy w buforze 96 B przechowuje
   parametry wiatru, więc bufor obsługuje wyłącznie `FoliageRenderer`.
3. Przed wszystkimi przebiegami klatki wywołaj raz `foliage.update(queue, &wind, time_seconds)`
   z `FoliageWindConfig`. To jedyny zapis parametrów animacji, 64 B.
   Wywołaj `foliage.draw(&mut pass, kind, &frustum, chunks.iter(), resolve)`
   po zwykłej geometrii, także gdy lista zwykłych obiektów jest pusta.
   `resolve(BatchKey) -> Option<FoliageMesh<'_>>` pożycza bufory, zakres i grupę
   materiału z cache. Brakujące zasoby są pomijane. Użyj `CullingFrustum::from_view_proj`
   odpowiednio dla światła lub kamery. Test AABB uwzględnia maksymalne wychylenie.

| `FoliagePass` | Miejsce | Macierz |
|---|---|---|
| `Shadow` | przed zamknięciem przebiegu cieni słonecznych | `light_view_proj` |
| `Contact` | w przebiegu geometrii `ContactPass::record`, przed obliczeniem widoczności, gdy włączony | `view_proj` |
| `Scene { shadows: &self.shadow_bind_group, contacts: self.contact.binding() }` | przed `drop(pass)` w scenie HDR | `view_proj` |

Shader wyznacza ugięcie według wysokości oraz fazy rośliny, z podmuchem próbkowanym u nasady.
Normalne wykorzystują odwrotną transpozycję jakobianu deformacji, a styczne jego
bezpośrednie działanie i znak orientacji. Akceptowana jest kolejka `Opaque` z istniejącym
`fs_main`. Wycinanie według alfa, przezroczystość i malowane wagi gałęzi pozostają poza modułem.

## Weryfikacja

W PowerShell 7 uruchom `./crates/cairn-render/src/next_12_foliage_instances/check.ps1 -Gpu`
z katalogu repozytorium. Skrypt korzysta z gotowych bibliotek debug i jednego procesu
`rustc --test`. Bez `-Gpu` wykonuje testy CPU i Naga. Plik `draw_check.rs` zawiera
przykład przepływu od generatora terenu do trzech przebiegów. Test 32 × 32 porównuje
normalne sceny i kontaktów w pamięci, z tolerancją jednego poziomu RGBA8.
