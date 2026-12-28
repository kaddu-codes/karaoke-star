//! German interface text, looked up by the English text (like a Python
//! dict). Words missing here stay English. Pure.
//!
//! Informal "du", as games usually are. Controller and brand names stay.

pub fn word(en: &str) -> Option<&'static str> {
    Some(match en {
        // Singing.
        "Together" => "Zusammen",
        "Paused" => "Pausiert",
        "Skip intro" => "Intro überspringen",
        "Skip outro" => "Outro überspringen",
        "Background: video" => "Hintergrund: Video",
        "Background: visualiser" => "Hintergrund: Visualisierung",
        "Background: picture" => "Hintergrund: Bild",
        "Background: plain" => "Hintergrund: schlicht",
        "This song's video can't be played." => {
            "Das Video dieses Lieds lässt sich nicht abspielen."
        }
        "Easy" => "Leicht",
        "Medium" => "Mittel",
        "Hard" => "Schwer",

        // Results.
        "And the winner is\u{2026}" => "Und gewonnen hat\u{2026}",
        "Well sung!" => "Gut gesungen!",
        "A draw!" => "Unentschieden!",
        "No winner this time" => "Diesmal kein Sieger",
        "No singing was heard" => "Es war kein Gesang zu hören",
        "All golden notes hit" => "Alle goldenen Noten getroffen",
        "Strongest finish" => "Stärkstes Finale",
        "Notes" => "Noten",
        "Golden notes" => "Goldene Noten",
        "Perfect lines" => "Perfekte Zeilen",
        "Perfect!" => "Perfekt!",
        "Press Start" => "Drücke Start",
        "Hold" => "Halte",
        "to quit" => "zum Beenden",
        "Next song" => "Nächstes Lied",
        "Sing again" => "Nochmal singen",
        "Show note list" => "Notenliste zeigen",
        "Hide note list" => "Notenliste ausblenden",
        "Change players" => "Sänger wechseln",
        "New personal best" => "Neue persönliche Bestleistung",
        "a new record for this song" => "einem neuen Rekord für dieses Lied",
        "New record for this song!" => "Neuer Rekord für dieses Lied!",
        "Thanks for singing!" => "Danke fürs Singen!",
        "Scoring is off" => "Punkte sind aus",
        "Save to a profile" => "In einem Profil speichern",
        "A name for the new profile" => "Ein Name für das neue Profil",
        "Guest, not saved" => "Gast, nicht gespeichert",

        // The song list.
        "Songs" => "Lieder",
        "Title, artist, genre, year, language" => "Titel, Interpret, Genre, Jahr, Sprache",
        "Clear" => "Leeren",
        "All" => "Alle",
        "Duets" => "Duette",
        "With video" => "Mit Video",
        "Not sung yet" => "Noch nicht gesungen",
        "Title" => "Titel",
        "Artist" => "Interpret",
        "Other" => "Andere",
        "Duet" => "Duett",
        "Video" => "Video",
        "Surprise me" => "Überrasch mich",
        "Sing" => "Singen",
        "Space" => "Leerzeichen",
        "Delete" => "Löschen",
        "No songs match" => "Keine passenden Lieder",
        "Looking for songs\u{2026}" => "Suche Lieder\u{2026}",
        "Back" => "Zurück",
        "Search" => "Suchen",
        "Filters" => "Filter",
        "Previous or next letter" => "Voriger oder nächster Buchstabe",
        "Settings" => "Einstellungen",
        "Type" => "Tippen",
        "Close keyboard" => "Tastatur schließen",
        "Add a folder in Settings (Menu), Library and controls" => {
            "Füge einen Ordner hinzu: Einstellungen (Menü), Bibliothek und Steuerung"
        }

        // Hints and shared words.
        "Select" => "Auswählen",
        "Adjust" => "Ändern",
        "Section" => "Bereich",
        "Close" => "Schließen",
        "Move" => "Bewegen",
        "Reset section" => "Bereich zurücksetzen",
        "Done" => "Fertig",
        "Cancel" => "Abbrechen",
        "Change" => "Wechseln",
        "Next" => "Weiter",
        "Start" => "Start",
        "Remove" => "Entfernen",
        "Add" => "Hinzufügen",

        // The players screen.
        "Who\u{2019}s singing?" => "Wer singt?",
        "Guest" => "Gast",
        "Sitting out" => "Setzt aus",
        "Sings" => "Singt",
        "Difficulty" => "Schwierigkeit",
        "Back to songs" => "Zurück zu den Liedern",
        "Score is not saved" => "Punkte werden nicht gespeichert",
        "Mic is ignored" => "Mikro wird ignoriert",
        "First time on this song" => "Zum ersten Mal bei diesem Lied",
        "Plug in a mic to join" => "Schließ ein Mikro an, um mitzumachen",
        "No microphone found. Plug one in, or start to just watch." => {
            "Kein Mikrofon gefunden. Schließ eines an oder starte zum Zuschauen."
        }
        "Next player" => "Nächster Sänger",
        "New singer" => "Neuer Sänger",
        "A name for the new singer" => "Ein Name für den neuen Sänger",
        "That name is taken" => "Diesen Namen gibt es schon",

        // The pause menu.
        "Resume" => "Weiter",
        "Restart song" => "Lied neu starten",
        "Quit to songs" => "Zurück zu den Liedern",
        "Background" => "Hintergrund",
        "Visualiser" => "Visualisierung",
        "Picture" => "Bild",
        "Plain" => "Schlicht",
        "Dimming" => "Abdunkeln",
        "Original singer" => "Originalgesang",
        "Lyric timing, this song only" => "Text-Timing, nur dieses Lied",
        "Restart this song?" => "Dieses Lied neu starten?",
        "Change players?" => "Sänger wechseln?",
        "Quit to songs?" => "Zurück zu den Liedern?",
        "Restart" => "Neu starten",
        "Quit" => "Beenden",
        "The score so far will be lost." => "Die bisherigen Punkte gehen verloren.",
        "The song starts over." => "Das Lied beginnt von vorn.",

        // Settings.
        "Look" => "Aussehen",
        "Sound" => "Ton",
        "Singing" => "Singen",
        "Library and controls" => "Bibliothek und Steuerung",
        "Microphones" => "Mikrofone",
        "Profiles" => "Profile",
        "Live preview" => "Live-Vorschau",
        "Theme" => "Design",
        "Changes the whole app" => "Ändert die ganze App",
        "Clean" => "Klar",
        "Arcade" => "Arcade",
        "Sparkles" => "Funkeln",
        "Off also stops moving backgrounds" => "Aus hält auch bewegte Hintergründe an",
        "Full" => "Voll",
        "Subtle" => "Dezent",
        "Off" => "Aus",
        "Text and bars" => "Text und Balken",
        "Large is easier to read from a sofa" => "Groß liest sich leichter vom Sofa",
        "Normal" => "Normal",
        "Large" => "Groß",
        "Syllables on the notes" => "Silben auf den Noten",
        "Small words above each bar" => "Kleine Wörter über jedem Balken",
        "Controller symbols" => "Controller-Symbole",
        "Auto: the last one used" => "Auto: der zuletzt benutzte",
        "Swap A and B" => "A und B tauschen",
        "Sensor bar" => "Sensorleiste",
        "Where it sits, for pointing with a Wii Remote" => {
            "Wo sie steht, zum Zeigen mit der Wii-Fernbedienung"
        }
        "Above the screen" => "Über dem Bild",
        "Below the screen" => "Unter dem Bild",
        "Confirm and back trade places" => "Bestätigen und Zurück tauschen die Plätze",
        "Plain is easiest on slow computers" => "Schlicht schont langsame Computer",
        "Makes lyrics easier to read" => "Macht den Text leichter lesbar",
        "Colours from the cover" => "Farben vom Cover",
        "The visualiser matches each song" => "Die Visualisierung passt zu jedem Lied",
        "Fullscreen" => "Vollbild",
        "F11 also switches it" => "F11 schaltet es auch um",
        "Show on" => "Zeigen auf",
        "The screen for the game" => "Der Bildschirm für das Spiel",
        "Any" => "Beliebig",
        "Output" => "Ausgabe",
        "System follows your desktop" => "System folgt deinem Desktop",
        "System" => "System",
        "Music" => "Musik",
        "Same loudness" => "Gleiche Lautstärke",
        "Plays every song about equally loud" => "Spielt alle Lieder etwa gleich laut",
        "For songs with separate vocals" => "Für Lieder mit getrenntem Gesang",
        "Song preview" => "Hörprobe",
        "Plays the selected song while you browse" => "Spielt das gewählte Lied beim Stöbern",
        "Preview volume" => "Lautstärke der Hörprobe",
        "Scoring" => "Punkte",
        "Turn off to just sing" => "Aus, um einfach nur zu singen",
        "Scroll speed" => "Scrolltempo",
        "How far ahead you see notes" => "Wie weit du die Noten im Voraus siehst",
        "Slow" => "Langsam",
        "Fast" => "Schnell",
        "Difficulty for guests" => "Schwierigkeit für Gäste",
        "Saved singers keep their own" => "Gespeicherte Sänger behalten ihre eigene",
        "Add a song folder" => "Liederordner hinzufügen",
        "Opens a folder window: pick one with the mouse" => {
            "Öffnet ein Ordnerfenster: wähle mit der Maus"
        }
        "Look for new songs" => "Nach neuen Liedern suchen",
        "Reads every song folder again" => "Liest alle Liederordner neu ein",
        "Look again" => "Neu suchen",
        "No song folders yet" => "Noch keine Liederordner",
        "This folder can't be found" => "Dieser Ordner ist nicht zu finden",
        "Sensitivity: the mark is how loud you must sing" => {
            "Empfindlichkeit: so laut musst du mindestens singen"
        }
        "No microphones found" => "Keine Mikrofone gefunden",
        "Plug one in and it shows up here" => "Schließ eines an, dann erscheint es hier",
        "Swap the two identical mics" => "Die zwei gleichen Mikros tauschen",
        "Mics with the same name can only be told apart by their order" => {
            "Mikros mit gleichem Namen unterscheidet nur ihre Reihenfolge"
        }
        "Player" => "Spieler",
        "Off: never used, such as a laptop's own mic" => {
            "Aus: nie benutzt, etwa das eingebaute Mikro eines Laptops"
        }
        "Mic delay" => "Mikro-Verzögerung",
        "Sound effects" => "Soundeffekte",
        "Clicks, the record scratch, applause" => "Klicks, das Plattenkratzen, Applaus",
        "Test mics" => "Mikros testen",
        "Sensitivity: sing past the mark" => "Empfindlichkeit: über die Marke singen",
        "Delay" => "Verzögerung",
        "Not tested yet: Test mics sets it" => "Noch nicht getestet: Mikros testen stellt es ein",
        "Beeps on the speakers, not headphones: hold the mics near and stay quiet" => {
            "Töne über Lautsprecher, nicht Kopfhörer: Mikros davor halten, leise sein"
        }
        "Stop" => "Stopp",
        "The beeps could not be played" => "Die Töne ließen sich nicht abspielen",
        "overloads: turn its gain down" => "übersteuert: Pegel runter",
        "faint: speakers up" => "leise: Lautsprecher lauter",
        "unsteady: test again" => "schwankt: noch mal testen",
        "Raise it if your trail lags behind the notes" => {
            "Erhöhen, wenn deine Spur den Noten hinterherhinkt"
        }
        "Profile" => "Profil",
        "Name" => "Name",
        "Rename" => "Umbenennen",
        "An animal, or one of your own" => "Ein Tier oder ein eigenes Bild",
        "Used whenever this singer sings" => "Gilt immer, wenn dieser Sänger singt",
        "Delete profile" => "Profil löschen",
        "Its scores go too" => "Seine Punkte werden mitgelöscht",
        "Delete this profile and all its scores?" => "Dieses Profil und alle seine Punkte löschen?",
        "New profile" => "Neues Profil",
        "Profiles keep scores and difficulty" => "Profile merken sich Punkte und Schwierigkeit",
        "Your own pictures" => "Eigene Bilder",
        "Put images in this folder, then pick them above" => {
            "Leg Bilder in diesen Ordner und wähle sie oben aus"
        }
        "Open folder" => "Ordner öffnen",
        "Language" => "Sprache",

        // The built-in pictures.
        "Cat" => "Katze",
        "Bear" => "Bär",
        "Bunny" => "Hase",
        "Chicken" => "Huhn",
        "Fox" => "Fuchs",
        "Panda" => "Panda",
        "Koala" => "Koala",
        "Frog" => "Frosch",
        "Shrimp" => "Garnele",
        "Fish" => "Fisch",
        "Octopus" => "Krake",
        "Dog" => "Hund",
        "Penguin" => "Pinguin",
        "Owl" => "Eule",
        "Crab" => "Krabbe",
        "Turtle" => "Schildkröte",
        "Hamster" => "Hamster",
        "Unicorn" => "Einhorn",
        _ => return None,
    })
}
