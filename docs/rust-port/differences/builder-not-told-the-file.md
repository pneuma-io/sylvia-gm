# The Builder isn't told which file a character came from

- Part: Builder
- Why: no model needs to know which file or picture a saved character came with.
- Test: `the_builder_is_not_told_which_file_or_picture_a_character_came_with`.

What the Builder reads of an imported character leaves out `import_source` (the file's checksum, format,
container and size) and the asset that stands for its picture: the section reader, the import's preview and
answer, an opened draft and the reference copy. A file's name or path was never kept.

A copy saved from an opened draft has the same picture as before. Sylvia takes the saved character it was
opened from out of its own receipt for that draft (`opened_drafts`), in a later turn too, and ignores an
`import_source` in the draft itself. Once that character is deleted, the copy is saved without a picture.
