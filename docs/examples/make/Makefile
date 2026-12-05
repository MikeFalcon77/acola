CFLAGS ?= -O2 -Wall

hello: hello.o greet.o
	$(CC) $(LDFLAGS) -o $@ $^

clean:
	rm -f hello *.o

.PHONY: clean
