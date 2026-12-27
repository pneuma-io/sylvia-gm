# The Builder isn't told which file a character came from

- Part: Builder
- Why: no model needs to know which file or picture a saved character came with.
- Test: `the_builder_is_not_told_which_file_or_picture_a_character_came_with`; the recorded reader case
  `examples_profile`, whose copy of the character already left out the kept settings (D240).

What the Builder reads of an imported character leaves out `import_source` (the file's checksum, format,
container and size) and the asset that stands for its picture: the section reader, the import's preview and
answer, an opened draft and the reference copy. A file's name or path was never kept.

A saved character the Builder edits keeps its picture, under a new name too. Sylvia decides that by its own
records (`OpenedDrafts`): `open_character_profile` wrote the draft, and `edit_file` made each later version of
it, in this turn or an earlier one. A file written anew is another character and gets no picture, at the same
path or another, and an `import_source` in a draft is left out, which the check and the save then say. An edit is an edit however much it changes: one
`edit_file` that replaces the whole text is still the opened character, and keeps the picture. Once the character it was opened from is
deleted, an edited copy is saved without a picture.
