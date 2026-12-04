cmake_minimum_required(VERSION 3.16)
project(hello C)

set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

add_library(greet STATIC src/greet.c)
add_executable(hello src/hello.c)
target_link_libraries(hello PRIVATE greet)
