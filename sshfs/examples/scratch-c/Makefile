OBJ = obj/add.o obj/main.o
bin/app: $(OBJ)
	mkdir -p bin
	$(CC) -o $@ $(OBJ)
obj/%.o: src/%.c
	$(CC) -O2 -c -o $@ $<
