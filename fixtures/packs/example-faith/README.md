# Example Faith Studies (example pack)

`org.hearth.example.faith`: a made-up example of a Plugin API v1 content pack. It holds one course with placeholder lessons (`content/courses.json`) and a calendar overlay with two placeholder dates (`content/overlay.ics`). It has no real religious content. Overlay dates are read-only in the calendar and are never program dates.

Check and build it with the developer kit:

    hearth-cli plugin validate fixtures/packs/example-faith
    hearth-cli plugin pack fixtures/packs/example-faith

It is MIT (`LICENSE` here, the same text as `plugins/LICENSE`), like the rest of the plugin development kit.

The bundled `../example-faith.hpack` is signed with the Hearth maintainers' key. Rebuild and re-sign it (maintainers only, with `packs/keys/maintainers-dev.sk` present) with:

    UPDATE_PACK_FIXTURES=1 cargo test -p hearth-core example_faith_pack
