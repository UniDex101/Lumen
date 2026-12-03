print("Test Machine loading...")

Lumen.registry.register_block({
    id = "lumen:test_machine/machine",
    template = "minecraft:chest",
    hardness = 3.5,
    resistance = 3.5,
    display_name = "Test Machine",
})

-- Item is created automatically by the block registration (with_item).
-- Do not call register_item with the same ID.

Lumen.machine.declare({
    id = "lumen:test_machine/machine",
    slots = 9,
    display_name = "Test Machine",
})

print("Test Machine registered block, item and container.")
