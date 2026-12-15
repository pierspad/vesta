"""Copy vesta_plugin.py next to this file before installing."""
from vesta_plugin import TextInput, VestaPlugin

plugin = VestaPlugin()


@plugin.on_render("main")
@plugin.on_render("contains")
def render(_params):
    return TextInput("term", label="Required text", placeholder="e.g. train")


@plugin.on_flashcards_filter("contains")
def contains(sentences, language, values):
    term = values.get("term", "").strip().casefold()
    return [term in row["text"].casefold() for row in sentences]


if __name__ == "__main__":
    plugin.run()
