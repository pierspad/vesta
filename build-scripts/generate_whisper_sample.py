"""Generate original benchmark speech. Keep legacy filenames for older launchers."""
from pathlib import Path
import subprocess
import tempfile
import wave
import zipfile

LINES = [
    ("The last train arrived at seven.", "L'ultimo treno arrivò alle sette."),
    ("I was waiting outside the station.", "Aspettavo fuori dalla stazione."),
    ("A small dog ran across the square.", "Un cagnolino attraversò la piazza di corsa."),
    ("It stopped beside a blue bicycle.", "Si fermò accanto a una bicicletta blu."),
    ("There was a letter in the basket.", "Nel cestino c'era una lettera."),
    ("My name was on the envelope.", "Sulla busta c'era il mio nome."),
    ("I opened it and found a map.", "La aprii e trovai una mappa."),
    ("The road led straight to the river.", "La strada portava dritto al fiume."),
    ("I followed the dog down the hill.", "Seguii il cane giù per la collina."),
    ("We reached the bridge just before sunset.", "Raggiungemmo il ponte poco prima del tramonto."),
    ("Someone was playing the piano.", "Qualcuno suonava il pianoforte."),
    ("I recognized the song at once.", "Riconobbi subito la canzone."),
    ("My sister was sitting by the water.", "Mia sorella era seduta vicino all'acqua."),
    ("She smiled and waved at me.", "Mi sorrise e mi salutò con la mano."),
    ("We walked home together.", "Tornammo a casa insieme a piedi."),
]


def stamp(seconds):
    return f"00:{seconds // 60:02}:{seconds % 60:02},000"


def generate(folder):
    stem = "detour_clip_90s"
    audio = folder / "speech.wav"
    segment = folder / "line.wav"
    video = folder / (stem + ".mp4")
    with wave.open(str(audio), "wb") as out:
        for index, (line, _) in enumerate(LINES):
            subprocess.run(["espeak-ng", "-v", "en", "-s", "145", "-w", segment, line], check=True)
            with wave.open(str(segment), "rb") as src:
                rate = src.getframerate()
                if not index:
                    out.setparams(src.getparams())
                if src.getnframes() > rate * 5:
                    raise ValueError(f"Speech exceeds cue {index + 1}")
                out.writeframes(src.readframes(src.getnframes()))
                silence = rate * (index + 1) * 6 - out.tell()
                out.writeframes(bytes(silence * src.getsampwidth() * src.getnchannels()))
    subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "color=c=navy:s=320x180:r=5",
                    "-i", audio, "-t", "90", "-c:v", "libx264", "-c:a", "aac", video], check=True)
    Path("dist-out").mkdir(exist_ok=True)
    with zipfile.ZipFile("dist-out/whisper-bench-sample.zip", "w") as archive:
        archive.write(video, video.name)
        for column, lang in enumerate(("en", "it")):
            cues = [f"{i+1}\n{stamp(i*6)} --> {stamp(i*6+5)}\n{pair[column]}\n" for i, pair in enumerate(LINES)]
            archive.writestr(f"{stem}_{lang}.srt", "\n".join(cues))


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        generate(Path(tmp))
