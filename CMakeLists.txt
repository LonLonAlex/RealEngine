cmake_minimum_required(VERSION 3.24)
project(RBX2EXE LANGUAGES C CXX)

if(NOT EXISTS "${CMAKE_CURRENT_SOURCE_DIR}/engine/CMakeLists.txt")
    message(FATAL_ERROR "Engine source is missing. Run git submodule update --init --recursive.")
endif()

add_subdirectory(engine)

set(_rbx2exe_bin_dir "${CMAKE_BINARY_DIR}/bin/$<CONFIG>")
set(_rbx2exe_targets
    CondeCodeStudio CondeCodePlayer
    ccs_tests ccs_physics_tests ccs_scheduler_tests ccs_undo_tests
    ccs_luau_tests ccs_play_tests ccs_character_tests ccs_api_tests
    ccs_gui_tests ccs_scripttool_tests ccs_rbxlx_tests ccs_perf_tests
    ccs_fuzz_tests ccs_debugger_tests ccs_csg_tests ccs_terrain_tests
    ccs_terrain_collide_tests
)
foreach(_target IN LISTS _rbx2exe_targets)
    if(TARGET "${_target}")
        set_target_properties("${_target}" PROPERTIES
            RUNTIME_OUTPUT_DIRECTORY "${_rbx2exe_bin_dir}")
    endif()
endforeach()

set_target_properties(CondeCodeStudio PROPERTIES OUTPUT_NAME "RBX2EXE")
